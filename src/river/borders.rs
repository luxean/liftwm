use wayland_client::{
    QueueHandle, delegate_noop,
    globals::GlobalList,
    protocol::{
        wl_buffer::WlBuffer, wl_compositor::WlCompositor, wl_region::WlRegion,
        wl_surface::WlSurface,
    },
};
use wayland_protocols::wp::{
    single_pixel_buffer::v1::client::wp_single_pixel_buffer_manager_v1::WpSinglePixelBufferManagerV1,
    viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter},
};

use super::{Edges, Rect, River, Window};
use crate::{
    config::{Color, Settings},
    protocol::wm::river_decoration_v1::RiverDecorationV1,
};

pub(super) struct Frame {
    pub content: Rect,
    pub edges: Edges,
    pub width: i32,
}

impl Frame {
    pub fn new(rect: Rect, area: Rect, floating: bool, settings: &Settings) -> Self {
        let mut width = i32::from(settings.border_width);
        if floating || !settings.smart_borders {
            let content = rect.inset(width);
            return Self {
                content,
                edges: Edges::all(),
                width: content.x - rect.x,
            };
        }

        // Every split is owned by the tile on its right or below it.
        let mut edges = Edges::empty();
        if rect.x > area.x {
            edges |= Edges::Left;
            width = width.min(rect.w - 1);
        }
        if rect.y > area.y {
            edges |= Edges::Top;
            width = width.min(rect.h - 1);
        }
        let left = if edges.contains(Edges::Left) {
            width
        } else {
            0
        };
        let top = if edges.contains(Edges::Top) { width } else { 0 };
        Self {
            content: Rect {
                x: rect.x + left,
                y: rect.y + top,
                w: rect.w - left,
                h: rect.h - top,
            },
            edges,
            width,
        }
    }

    pub fn stripe(&self, width: i32, height: i32, thickness: u16) -> Rect {
        let top = if self.edges.contains(Edges::Top) {
            self.width
        } else {
            0
        };
        Rect {
            x: 0,
            y: -top,
            w: width.min(self.content.w),
            h: i32::from(thickness).min(height.min(self.content.h) + top),
        }
    }
}

pub(super) struct Decorations {
    compositor: WlCompositor,
    viewporter: WpViewporter,
    pixels: WpSinglePixelBufferManagerV1,
    stripe: Option<Stripe>,
}

struct Stripe {
    window: Window,
    surface: WlSurface,
    decoration: RiverDecorationV1,
    viewport: WpViewport,
    color: Color,
    rect: Rect,
}

impl Drop for Stripe {
    fn drop(&mut self) {
        self.decoration.destroy();
        self.viewport.destroy();
        self.surface.destroy();
    }
}

impl Decorations {
    pub fn bind(globals: &GlobalList, qh: &QueueHandle<River>) -> Option<Self> {
        Some(Self {
            compositor: globals.bind(qh, 1..=1, ()).ok()?,
            viewporter: globals.bind(qh, 1..=1, ()).ok()?,
            pixels: globals.bind(qh, 1..=1, ()).ok()?,
            stripe: None,
        })
    }

    pub fn update(
        &mut self,
        target: Option<(&Window, Rect)>,
        color: Color,
        qh: &QueueHandle<River>,
    ) {
        let Some((window, rect)) = target else {
            self.stripe = None;
            return;
        };
        if let Some(stripe) = &mut self.stripe
            && &stripe.window == window
            && stripe.color.0 == color.0
        {
            if stripe.rect != rect {
                stripe.resize(rect);
            }
            return;
        }

        let surface = self.compositor.create_surface(qh, ());
        let decoration = window.get_decoration_above(&surface, qh, ());
        let viewport = self.viewporter.get_viewport(&surface, qh, ());
        let empty = self.compositor.create_region(qh, ());
        surface.set_input_region(Some(&empty));
        empty.destroy();
        let [r, g, b] = color.0;
        let pixel = self
            .pixels
            .create_u32_rgba_buffer(r, g, b, u32::MAX, qh, ());
        surface.attach(Some(&pixel), 0, 0);
        let mut stripe = Stripe {
            window: window.clone(),
            surface,
            decoration,
            viewport,
            color,
            rect,
        };
        stripe.resize(rect);
        pixel.destroy();
        self.stripe = Some(stripe);
    }
}

impl Stripe {
    fn resize(&mut self, rect: Rect) {
        self.rect = rect;
        self.decoration.set_offset(rect.x, rect.y);
        self.viewport.set_destination(rect.w, rect.h);
        self.surface.damage(0, 0, rect.w, rect.h);
        self.decoration.sync_next_commit();
        self.surface.commit();
    }
}

delegate_noop!(River: ignore WlCompositor);
delegate_noop!(River: ignore WlSurface);
delegate_noop!(River: ignore WlBuffer);
delegate_noop!(River: ignore WlRegion);
delegate_noop!(River: ignore WpViewporter);
delegate_noop!(River: ignore WpViewport);
delegate_noop!(River: ignore WpSinglePixelBufferManagerV1);
delegate_noop!(River: ignore RiverDecorationV1);

#[cfg(test)]
mod tests {
    use super::*;

    fn smart() -> Settings {
        let mut settings = Settings::default();
        settings.smart_borders = true;
        settings.border_width = 1;
        settings
    }

    #[test]
    fn tiled_edges_are_relative_to_the_usable_area() {
        let area = Rect {
            x: -800,
            y: 30,
            w: 800,
            h: 600,
        };
        let lone = Frame::new(area, area, false, &smart());
        assert!(lone.edges.is_empty());
        assert_eq!(lone.content, area);
        let tile = Rect {
            x: -400,
            y: 330,
            w: 400,
            h: 300,
        };
        let frame = Frame::new(tile, area, false, &smart());
        assert_eq!(frame.edges, Edges::Left | Edges::Top);
        assert_eq!(
            frame.content,
            Rect {
                x: -399,
                y: 331,
                w: 399,
                h: 299
            }
        );
        assert_eq!(
            frame.stripe(400, 300, 2),
            Rect {
                x: 0,
                y: -1,
                w: 399,
                h: 2
            }
        );
        let floating = Frame::new(tile, area, true, &smart());
        assert_eq!(floating.edges, Edges::all());
        assert_eq!(floating.content, tile.inset(1));
    }

    #[test]
    fn tiny_tiles_leave_room_for_content_and_clip_the_stripe() {
        let tile = Rect {
            x: 10,
            y: 10,
            w: 1,
            h: 1,
        };
        let frame = Frame::new(tile, Rect::default(), false, &smart());
        assert_eq!(frame.width, 0);
        assert_eq!(frame.content, tile);
        assert_eq!(
            frame.stripe(5, 5, 2),
            Rect {
                x: 0,
                y: 0,
                w: 1,
                h: 1
            }
        );
    }
}
