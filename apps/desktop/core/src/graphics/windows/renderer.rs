//! Skia wraps the default, double-buffered framebuffer of the native child.

use std::num::NonZeroU32;

use anyhow::{Context as _, Result};
use glutin::config::{ConfigTemplateBuilder, GlConfig};
use glutin::context::{ContextAttributesBuilder, PossiblyCurrentContext};
use glutin::display::{Display, DisplayApiPreference, GlDisplay as _};
use glutin::prelude::{GlSurface as _, NotCurrentGlContext as _, PossiblyCurrentGlContext as _};
use glutin::surface::{Surface as GlSurface, SurfaceAttributesBuilder, WindowSurface};
use mannie_plugin_sdk::services::graphics::{
    GraphicsColor, GraphicsError, GraphicsOverlay, GraphicsRectangle, GraphicsScene, GraphicsShape,
    OUTLINE_DEVICE_PIXELS,
};
use raw_window_handle::{Win32WindowHandle, WindowsDisplayHandle};
use skia_safe::gpu::{self, DirectContext, SurfaceOrigin, backend_render_targets, gl};
use skia_safe::{Canvas, Color, ColorType, Paint, Surface, paint};

use super::geometry::DrawingArea;

pub(super) struct Renderer {
    target: Surface,
    skia: DirectContext,
    context: PossiblyCurrentContext,
    surface: GlSurface<WindowSurface>,
    samples: usize,
    stencil: usize,
    #[cfg(feature = "validation")]
    pub(super) pixels: Option<super::validation::FramePixels>,
}

impl Renderer {
    pub(super) fn new(window: Win32WindowHandle) -> Result<Self> {
        let raw = window.into();
        // SAFETY: the calling thread owns the live child and its HINSTANCE,
        // and its owner retains it beyond the lifetime of every glutin object.
        let display = unsafe {
            Display::new(
                WindowsDisplayHandle::new().into(),
                DisplayApiPreference::Wgl(Some(raw)),
            )
        }?;

        let template = ConfigTemplateBuilder::new()
            .compatible_with_native_window(raw)
            .with_alpha_size(8)
            .with_stencil_size(8)
            .build();
        // SAFETY: template contains only the live child passed to this display.
        let config = unsafe { display.find_configs(template) }?
            .min_by_key(GlConfig::num_samples)
            .context("no WGL window pixel format")?;

        let attributes = ContextAttributesBuilder::new().build(Some(raw));
        // SAFETY: config came from this display and raw names its live child.
        let context = unsafe { display.create_context(&config, &attributes) }?;
        let attributes = SurfaceAttributesBuilder::<WindowSurface>::new().build(
            raw,
            NonZeroU32::MIN,
            NonZeroU32::MIN,
        );
        // SAFETY: the hidden 1x1 child owns this pixel format and outlives the surface.
        let surface = unsafe { display.create_window_surface(&config, &attributes) }?;
        let context = context.make_current(&surface)?;
        let interface = gl::Interface::new_load_with_cstr(|name| {
            if name == c"eglGetCurrentDisplay" {
                return std::ptr::null();
            }

            display.get_proc_address(name)
        })
        .context("Skia could not load WGL's OpenGL entry points")?;

        let mut skia = gpu::direct_contexts::make_gl(interface, None)
            .context("Skia could not initialize its OpenGL context")?;

        let samples = usize::from(config.num_samples());
        let stencil = usize::from(config.stencil_size());
        let target = framebuffer(&mut skia, (1, 1), samples, stencil)?;
        Ok(Self {
            target,
            skia,
            context,
            surface,
            samples,
            stencil,
            #[cfg(feature = "validation")]
            pixels: None,
        })
    }

    pub(super) fn draw(
        &mut self,
        area: &DrawingArea,
        scene: &GraphicsScene,
    ) -> Result<(), GraphicsError> {
        self.present(area, scene).map_err(|error| {
            tracing::warn!(%error, "could not present the native graphics frame");
            GraphicsError::RenderFailed
        })
    }

    fn present(&mut self, area: &DrawingArea, scene: &GraphicsScene) -> Result<()> {
        self.context.make_current(&self.surface)?;

        let size = (area.width, area.height);

        if size != (self.target.width(), self.target.height()) {
            // WGL follows the HWND's client size. Only Skia's wrapper retains
            // its old dimensions, and must be recreated after SetWindowPos.
            self.target = framebuffer(&mut self.skia, size, self.samples, self.stencil)?;
        }

        paint_scene(self.target.canvas(), area, scene);
        self.skia
            .flush_and_submit()
            .context("Skia failed to submit the frame")?;

        #[cfg(feature = "validation")]
        let pixels = super::validation::FramePixels::read(&mut self.target, area, scene);
        self.surface.swap_buffers(&self.context)?;
        #[cfg(feature = "validation")]
        {
            self.pixels = Some(pixels);
        }
        Ok(())
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "bounded rotation degrees fit Skia's f32 angle"
)]
fn draw_rotated_rect(canvas: &Canvas, rect: skia_safe::Rect, rotation: f64, paint: &mut Paint) {
    if rotation == 0.0 {
        paint.set_anti_alias(false);
        canvas.draw_rect(rect, paint);
        return;
    }

    paint.set_anti_alias(true);
    canvas.save();
    canvas.rotate(rotation as f32, Some(rect.center()));
    canvas.draw_rect(rect, paint);
    canvas.restore();
}

fn paint_scene(canvas: &Canvas, area: &DrawingArea, scene: &GraphicsScene) {
    canvas.clear(color(scene.background));

    let mut fill_paint = Paint::default();

    for GraphicsShape::Rectangle(rect) in &scene.shapes {
        fill_paint.set_color(color(rect.color));
        draw_rotated_rect(
            canvas,
            area.rectangle(*rect, scene.view),
            rect.rotation,
            &mut fill_paint,
        );
    }

    // Stroke in device space, then let the framebuffer clip the original edges.
    let mut stroke_paint = Paint::default();
    stroke_paint
        .set_style(paint::Style::Stroke)
        .set_stroke_width(OUTLINE_DEVICE_PIXELS);

    for overlay in &scene.overlays {
        match overlay {
            GraphicsOverlay::RectangleOutline(rect) => {
                stroke_paint.set_color(color(rect.color));
                draw_rotated_rect(
                    canvas,
                    area.rectangle(*rect, scene.view),
                    rect.rotation,
                    &mut stroke_paint,
                );
            }
            GraphicsOverlay::Line(line) => {
                let (start, end) = area.line(*line, scene.view);
                let vertical = (start.x - end.x).abs() < f32::EPSILON;
                let horizontal = (start.y - end.y).abs() < f32::EPSILON;
                stroke_paint
                    .set_anti_alias(!(vertical || horizontal))
                    .set_color(color(line.color));
                canvas.draw_line(start, end, &stroke_paint);
            }
            GraphicsOverlay::Handle(handle) => {
                let rect = area.handle(*handle, scene.view);

                if handle.round {
                    fill_paint
                        .set_anti_alias(true)
                        .set_color(color(handle.fill));
                    canvas.draw_oval(rect, &fill_paint);
                    stroke_paint
                        .set_anti_alias(true)
                        .set_color(color(handle.stroke));
                    canvas.draw_oval(rect, &stroke_paint);
                } else {
                    fill_paint.set_color(color(handle.fill));
                    draw_rotated_rect(canvas, rect, handle.rotation, &mut fill_paint);
                    stroke_paint.set_color(color(handle.stroke));
                    draw_rotated_rect(canvas, rect, handle.rotation, &mut stroke_paint);
                }
            }
            GraphicsOverlay::Marquee(marquee) => {
                let rect = area.rectangle(
                    GraphicsRectangle::new(
                        marquee.x,
                        marquee.y,
                        marquee.width,
                        marquee.height,
                        marquee.stroke,
                    ),
                    scene.view,
                );
                fill_paint.set_anti_alias(false).set_color(Color::from_argb(
                    marquee.fill_alpha,
                    marquee.fill.red,
                    marquee.fill.green,
                    marquee.fill.blue,
                ));
                canvas.draw_rect(rect, &fill_paint);
                stroke_paint
                    .set_anti_alias(false)
                    .set_color(color(marquee.stroke));
                canvas.draw_rect(rect, &stroke_paint);
            }
        }
    }
}

fn framebuffer(
    context: &mut DirectContext,
    size: (i32, i32),
    samples: usize,
    stencil: usize,
) -> Result<Surface> {
    // WGL renders directly to the child window's default framebuffer (ID 0).
    let info = gl::FramebufferInfo {
        fboid: 0,
        format: gl::Format::RGBA8.into(),
        ..Default::default()
    };
    let backend = backend_render_targets::make_gl(size, samples, stencil, info);
    gpu::surfaces::wrap_backend_render_target(
        context,
        &backend,
        SurfaceOrigin::BottomLeft,
        ColorType::RGBA8888,
        None,
        None,
    )
    .context("Skia could not wrap the window framebuffer")
}

fn color(value: GraphicsColor) -> Color {
    Color::from_rgb(value.red, value.green, value.blue)
}

impl Drop for Renderer {
    fn drop(&mut self) {
        // Skia can delete driver resources only with the right context current.
        // After context loss it must abandon its references without calling GL.
        if self.context.make_current(&self.surface).is_ok() {
            self.skia.release_resources_and_abandon();
            if let Err(error) = self.context.make_not_current_in_place() {
                tracing::debug!(%error, "could not detach the retired graphics context");
            }
        } else {
            self.skia.abandon();
        }
    }
}

#[cfg(test)]
mod tests {
    use mannie_plugin_sdk::services::graphics::{
        GraphicsHandle, GraphicsLine, GraphicsMarquee, GraphicsPlacement, GraphicsRect,
        GraphicsRectangle, GraphicsTransform,
    };
    use windows::Win32::Foundation::RECT;

    use super::*;

    #[test]
    fn raster_snapshot_keeps_paint_order_and_two_device_pixels_at_each_true_edge() {
        let background = GraphicsColor::new(10, 10, 10);
        let fill = GraphicsColor::new(0, 64, 255);
        let outline = GraphicsColor::new(255, 255, 255);
        let rect = GraphicsRectangle::new(28.0, 4.0, 48.0, 120.0, fill);
        let bounds = GraphicsRect::new(0.0, 0.0, 256.0, 256.0);
        let clip = GraphicsRect::new(0.0, 8.0, 256.0, 248.0);
        let client = RECT {
            left: 0,
            top: 0,
            right: 1024,
            bottom: 1024,
        };

        for (zoom, display_scale, left) in [(0.5, 1.25, 5), (1.0, 1.5, 12), (4.0, 2.0, 64)] {
            let placement = GraphicsPlacement::new(bounds, clip, display_scale, true);
            let area = DrawingArea::from_placement(&placement, client).unwrap();
            let mut target =
                skia_safe::surfaces::raster_n32_premul((area.width, area.height)).unwrap();
            let mut scene = GraphicsScene::new(
                background,
                GraphicsTransform::new(20.0, 8.0, zoom),
                vec![
                    GraphicsShape::Rectangle(GraphicsRectangle::new(
                        rect.x,
                        rect.y,
                        rect.width,
                        rect.height,
                        outline,
                    )),
                    GraphicsShape::Rectangle(rect),
                ],
                vec![
                    GraphicsOverlay::RectangleOutline(rect),
                    GraphicsOverlay::RectangleOutline(GraphicsRectangle::new(
                        rect.x,
                        rect.y,
                        rect.width,
                        rect.height,
                        outline,
                    )),
                ],
            );

            paint_scene(target.canvas(), &area, &scene);

            let pixels = target.peek_pixels().unwrap();
            let across = [left - 2, left - 1, left, left + 1].map(|x| pixels.get_color((x, 2)));
            assert_eq!(
                across,
                [
                    color(background),
                    color(outline),
                    color(outline),
                    color(fill)
                ]
            );
            assert_eq!(pixels.get_color((left + 5, 0)), color(fill));

            scene.overlays.clear();
            paint_scene(target.canvas(), &area, &scene);

            let pixels = target.peek_pixels().unwrap();
            assert_eq!(pixels.get_color((left - 1, 2)), color(background));
            assert_eq!(pixels.get_color((left, 2)), color(fill));
        }
    }

    #[test]
    fn handles_keep_their_screen_size_across_zooms_and_paint_above_the_outline() {
        let background = GraphicsColor::new(32, 34, 38);
        let fill = GraphicsColor::new(255, 0, 0);
        let outline = GraphicsColor::new(255, 255, 255);
        let handle_fill = GraphicsColor::new(255, 255, 255);
        let handle_stroke = GraphicsColor::new(24, 24, 27);
        let rect = GraphicsRectangle::new(40.0, 40.0, 40.0, 40.0, fill);
        let handle = GraphicsHandle::new(rect.x, rect.y, 8.0, handle_fill, handle_stroke);
        let bounds = GraphicsRect::new(0.0, 0.0, 256.0, 256.0);
        let client = RECT {
            left: 0,
            top: 0,
            right: 1024,
            bottom: 1024,
        };

        for (zoom, display_scale, corner, half) in [
            (0.5, 1.0, 10, 4),
            (1.0, 1.0, 20, 4),
            (4.0, 1.0, 80, 4),
            (0.5, 2.0, 20, 8),
            (1.0, 2.0, 40, 8),
            (4.0, 2.0, 160, 8),
        ] {
            let placement = GraphicsPlacement::new(bounds, bounds, display_scale, true);
            let area = DrawingArea::from_placement(&placement, client).unwrap();
            let mut target =
                skia_safe::surfaces::raster_n32_premul((area.width, area.height)).unwrap();
            let scene = GraphicsScene::new(
                background,
                GraphicsTransform::new(20.0, 20.0, zoom),
                vec![GraphicsShape::Rectangle(rect)],
                vec![
                    GraphicsOverlay::RectangleOutline(GraphicsRectangle::new(
                        rect.x,
                        rect.y,
                        rect.width,
                        rect.height,
                        outline,
                    )),
                    GraphicsOverlay::Handle(handle),
                ],
            );

            paint_scene(target.canvas(), &area, &scene);

            let pixels = target.peek_pixels().unwrap();
            let across_handle = [
                corner - half - 2,
                corner - half - 1,
                corner - half,
                corner - half + 1,
            ]
            .map(|x| pixels.get_color((x, corner)));
            assert_eq!(
                across_handle,
                [
                    color(background),
                    color(handle_stroke),
                    color(handle_stroke),
                    color(handle_fill),
                ]
            );
            assert_eq!(pixels.get_color((corner, corner)), color(handle_fill));
            assert_eq!(
                pixels.get_color((corner - 2, corner - 2)),
                color(handle_fill)
            );
        }
    }

    #[test]
    fn rotated_rectangles_and_offset_round_handles_paint_at_the_rotated_pixels() {
        let background = GraphicsColor::new(32, 34, 38);
        let fill = GraphicsColor::new(255, 0, 0);
        let white = GraphicsColor::new(255, 255, 255);
        let dark = GraphicsColor::new(24, 24, 27);
        // A 120x40 rectangle centered at (120, 120), rotated 90 degrees clockwise,
        // occupies x in [100, 140], y in [60, 180] instead of its old [60, 180] x [100, 140].
        let rect = GraphicsRectangle::new(60.0, 100.0, 120.0, 40.0, fill).with_rotation(90.0);
        let bounds = GraphicsRect::new(0.0, 0.0, 256.0, 256.0);
        let client = RECT {
            left: 0,
            top: 0,
            right: 256,
            bottom: 256,
        };
        let placement = GraphicsPlacement::new(bounds, bounds, 1.0, true);
        let area = DrawingArea::from_placement(&placement, client).unwrap();
        let mut target = skia_safe::surfaces::raster_n32_premul((area.width, area.height)).unwrap();
        let scene = GraphicsScene::new(
            background,
            GraphicsTransform::IDENTITY,
            vec![GraphicsShape::Rectangle(rect)],
            vec![
                GraphicsOverlay::Line(
                    GraphicsLine::new(140.0, 120.0, 140.0, 120.0, white)
                        .with_offsets((0.0, 0.0), (24.0, 0.0)),
                ),
                GraphicsOverlay::Handle(
                    GraphicsHandle::new(140.0, 120.0, 10.0, white, dark)
                        .with_offset(24.0, 0.0)
                        .with_round(true),
                ),
            ],
        );

        paint_scene(target.canvas(), &area, &scene);

        let pixels = target.peek_pixels().unwrap();
        // Inside rotated shape (top arm of vertical bar).
        assert_eq!(pixels.get_color((120, 75)), color(fill));
        // Inside old unrotated bounds (left arm), now background.
        assert_eq!(pixels.get_color((75, 120)), color(background));
        // Stem line at x = 150, y = 120 and circular rotation handle center at x = 164, y = 120.
        assert_eq!(pixels.get_color((150, 120)), color(white));
        assert_eq!(pixels.get_color((164, 120)), color(white));
    }

    #[test]
    fn marquee_overlay_blends_interior_and_strokes_border_over_shapes() {
        let background = GraphicsColor::new(20, 20, 20);
        let marquee_color = GraphicsColor::new(59, 130, 246);
        let bounds = GraphicsRect::new(0.0, 0.0, 256.0, 256.0);
        let client = RECT {
            left: 0,
            top: 0,
            right: 256,
            bottom: 256,
        };
        let placement = GraphicsPlacement::new(bounds, bounds, 1.0, true);
        let area = DrawingArea::from_placement(&placement, client).unwrap();
        let mut target = skia_safe::surfaces::raster_n32_premul((area.width, area.height)).unwrap();
        let scene = GraphicsScene::new(
            background,
            GraphicsTransform::IDENTITY,
            vec![],
            vec![GraphicsOverlay::Marquee(GraphicsMarquee::new(
                40.0,
                50.0,
                100.0,
                80.0,
                marquee_color,
                64,
                marquee_color,
            ))],
        );

        paint_scene(target.canvas(), &area, &scene);

        let pixels = target.peek_pixels().unwrap();
        // Outside marquee stays exact background.
        assert_eq!(pixels.get_color((10, 10)), color(background));
        // Border pixel is solid marquee stroke color.
        assert_eq!(pixels.get_color((40, 80)), color(marquee_color));
        // Interior pixel is tinted above background but strictly below solid stroke.
        let interior = pixels.get_color((90, 90));
        assert!(interior.b() > background.blue);
        assert!(interior.b() < marquee_color.blue);
    }
}
