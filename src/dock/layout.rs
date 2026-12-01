use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::GetClientRect;
use windows::core::Result;

use crate::config::{Appearance, DockEdge};

pub const PANEL_INSET: f32 = 6.0;

#[derive(Clone, Copy, PartialEq)]
pub struct DockSize {
    pub factor: f32,
    pub zoom: f32,
    pub icon: f32,
    pub spacing: f32,
    pub padding: f32,
}

impl DockSize {
    pub fn new(appearance: Appearance) -> Self {
        Self {
            factor: appearance.size_percent as f32 / 100.0,
            zoom: appearance.zoom_percent as f32 / 100.0,
            icon: appearance.icon_size as f32,
            spacing: appearance.icon_spacing as f32,
            padding: appearance.edge_padding as f32,
        }
    }

    pub fn panel_width(self, count: usize) -> f32 {
        (count as f32 * (self.icon + self.spacing) - self.spacing + self.padding * 2.0).max(96.0)
            * self.factor
    }

    pub fn panel_height(self) -> f32 {
        (self.icon + 28.0) * self.factor
    }

    pub fn side_room(self) -> f32 {
        (self.icon * 2.0 + 8.0) * (self.zoom / 0.68).max(1.0) * self.factor
    }

    pub fn headroom(self, edge: DockEdge) -> f32 {
        (self.icon * self.zoom + 16.0) * self.factor + if edge.vertical() { 234.0 } else { 58.0 }
    }

    pub fn radius(self) -> f32 {
        14.0 * self.factor
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct Layout {
    // Animation uses a bottom-facing coordinate system. The long axis runs
    // from start to end and the cross axis runs from the interior to the edge.
    pub width: f32,
    pub height: f32,
    pub scale: f32,
    pub count: usize,
    pub divider: Option<usize>,
    pub pixels: (u32, u32),
    pub dock: DockSize,
    pub edge: DockEdge,
}

impl Layout {
    pub fn for_window(hwnd: HWND, count: usize, dock: DockSize, edge: DockEdge) -> Result<Self> {
        let mut rect = RECT::default();
        unsafe { GetClientRect(hwnd, &mut rect)? };
        let scale = unsafe { GetDpiForWindow(hwnd) } as f32 / 96.0;
        let pixels = (rect.right as u32, rect.bottom as u32);
        let (width, height) = if edge.vertical() {
            (pixels.1, pixels.0)
        } else {
            pixels
        };
        Ok(Self {
            width: width as f32 / scale,
            height: height as f32 / scale,
            scale,
            count,
            divider: None,
            pixels,
            dock,
            edge,
        })
    }

    pub fn axis(self, point: POINT) -> f32 {
        (if self.edge.vertical() {
            point.y
        } else {
            point.x
        }) as f32
            / self.scale
    }

    pub fn client_bounds(self, bounds: Bounds) -> Bounds {
        match self.edge {
            DockEdge::Bottom => bounds,
            DockEdge::Left | DockEdge::Right => Bounds {
                x: if self.edge == DockEdge::Left {
                    self.height - bounds.y - bounds.height
                } else {
                    bounds.y
                },
                y: bounds.x,
                width: bounds.height,
                height: bounds.width,
            },
        }
    }

    pub fn icon(self, index: usize) -> (f32, f32, f32) {
        let size = self.icon_size();
        let gap = self.gap();
        let divider = self.divider_space();
        let total = self.count as f32 * (size + gap) - gap + divider;
        let offset = if self.divider.is_some_and(|slot| index >= slot) {
            divider
        } else {
            0.0
        };
        let left = (self.width - total) / 2.0 + index as f32 * (size + gap) + offset;
        (
            left,
            self.panel_top() + (self.panel_height() - size) / 2.0,
            size,
        )
    }

    pub fn panel_height(self) -> f32 {
        (self.height - PANEL_INSET).clamp(1.0, self.dock.panel_height())
    }

    pub fn panel_top(self) -> f32 {
        (self.height - self.panel_height() - PANEL_INSET).max(0.0)
    }

    pub fn base_width(self) -> f32 {
        let desired = self.dock.panel_width(self.count);
        desired.min(self.width * desired / (desired + self.dock.side_room()))
    }

    fn content_scale(self) -> f32 {
        (self.base_width() - self.divider_space()) / self.dock.panel_width(self.count)
    }

    pub fn divider_space(self) -> f32 {
        if self.divider.is_some() {
            (6.0 * self.dock.factor).min(self.base_width() / 4.0)
        } else {
            0.0
        }
    }

    pub fn icon_size(self) -> f32 {
        (self.dock.icon * self.dock.factor * self.content_scale())
            .min((self.panel_height() - 8.0 * self.dock.factor).max(1.0))
    }

    pub fn gap(self) -> f32 {
        self.dock.spacing * self.dock.factor * self.content_scale()
    }
}

#[derive(Clone, Copy)]
pub struct Bounds {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Bounds {
    pub fn inward_anchor(self, edge: DockEdge, scale: f32) -> POINT {
        let rect = self.pixels(scale);
        match edge {
            DockEdge::Bottom => POINT {
                x: (rect.left + rect.right) / 2,
                y: rect.top,
            },
            DockEdge::Left => POINT {
                x: rect.right,
                y: (rect.top + rect.bottom) / 2,
            },
            DockEdge::Right => POINT {
                x: rect.left,
                y: (rect.top + rect.bottom) / 2,
            },
        }
    }

    pub fn pixels(self, scale: f32) -> RECT {
        let px = |dip: f32| (dip * scale).round() as i32;
        RECT {
            left: px(self.x),
            top: px(self.y),
            right: px(self.x + self.width),
            bottom: px(self.y + self.height),
        }
    }
}

pub struct Scene {
    pub panel: Bounds,
    pub icons: Vec<Bounds>,
}

impl Scene {
    pub fn inward_anchor(&self, layout: Layout, index: usize) -> POINT {
        let mut anchor = self.icons[index].inward_anchor(layout.edge, layout.scale);
        let panel = self.panel.inward_anchor(layout.edge, layout.scale);
        match layout.edge {
            DockEdge::Bottom => {}
            DockEdge::Left => anchor.x = anchor.x.max(panel.x),
            DockEdge::Right => anchor.x = anchor.x.min(panel.x),
        }
        anchor
    }

    pub fn to_client(self, layout: Layout) -> Self {
        Self {
            panel: layout.client_bounds(self.panel),
            icons: self
                .icons
                .into_iter()
                .map(|icon| layout.client_bounds(icon))
                .collect(),
        }
    }

    pub fn overlay(&self, layout: Layout, index: usize) -> Bounds {
        let icon = self.icons[index];
        if layout.edge.vertical() {
            let inner = match layout.edge {
                DockEdge::Left => (self.panel.x + self.panel.width).max(icon.x + icon.width),
                _ => self.panel.x.min(icon.x),
            };
            let room = if layout.edge == DockEdge::Left {
                layout.height - inner
            } else {
                inner
            };
            let width = (room - 7.0).clamp(1.0, 222.0);
            let height = layout.width.min(49.0);
            return Bounds {
                x: if layout.edge == DockEdge::Left {
                    inner + 7.0
                } else {
                    (inner - width - 7.0).max(0.0)
                },
                y: (icon.y + (icon.height - height) / 2.0).clamp(0.0, layout.width - height),
                width,
                height,
            };
        }
        let width = (layout.width - 12.0).clamp(1.0, 222.0);
        Bounds {
            x: (icon.x + (icon.width - width) / 2.0).clamp(0.0, (layout.width - width).max(0.0)),
            y: (icon.y - 56.0).max(0.0),
            width,
            height: 49.0,
        }
    }

    pub fn hit(&self, point: POINT, scale: f32) -> Option<usize> {
        self.icons.iter().position(|icon| {
            let rect = icon.pixels(scale);
            point.x >= rect.left
                && point.x < rect.right
                && point.y >= rect.top
                && point.y < rect.bottom
        })
    }

    pub fn insertion(&self, point: POINT, scale: f32, vertical: bool) -> Option<(usize, f32)> {
        let first = self.icons.first()?;
        let last = self.icons.last()?;
        let x = point.x as f32 / scale;
        let y = point.y as f32 / scale;
        let inside_panel = x >= self.panel.x
            && x < self.panel.x + self.panel.width
            && y >= self.panel.y
            && y < self.panel.y + self.panel.height;
        if !inside_panel && self.hit(point, scale).is_none() {
            return None;
        }
        let start = |bounds: Bounds| if vertical { bounds.y } else { bounds.x };
        let end = |bounds: Bounds| {
            start(bounds)
                + if vertical {
                    bounds.height
                } else {
                    bounds.width
                }
        };
        let position = if vertical { y } else { x };
        let slot = self
            .icons
            .partition_point(|icon| position >= (start(*icon) + end(*icon)) / 2.0);
        let marker = if slot == 0 {
            (start(self.panel) + start(*first)) / 2.0
        } else if slot == self.icons.len() {
            (end(*last) + end(self.panel)) / 2.0
        } else {
            (end(self.icons[slot - 1]) + start(self.icons[slot])) / 2.0
        };
        Some((slot, marker))
    }
}
