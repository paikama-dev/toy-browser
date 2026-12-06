//! The native window.
//!
//! `winit` opens a macOS window and sends us events: the window changed size, the
//! window must be drawn again, the user closed the window. This module lays out the page
//! for the window width, draws the text into a `Canvas` for each frame, and copies the
//! frame to the window with `softbuffer`.
//!
//! ```text
//! operating system ──events──> winit event loop ──> App::window_event ──> App::redraw
//! window <──present── softbuffer surface <──copy── Canvas pixels <──draw text──┘
//! ```
//!
//! Event loop. A GUI program does not run from top to bottom and stop. It waits for an
//! event, handles it, and waits again. This loop is the "event loop". `winit` owns the
//! loop and calls the methods of `ApplicationHandler` for each event.
//!
//! Window surface. A window shows a rectangle of pixels. `softbuffer` gives the program
//! a frame buffer for that rectangle: one `u32` for each pixel, row by row from the top
//! left. The program writes the pixels on the CPU, then "presents" the buffer, and the
//! window shows it. Real browsers draw with the GPU, which is much faster.
//!
//! Pixel format. `softbuffer` reads each `u32` as `0x00RRGGBB`: the top byte is not
//! used, then red, green, and blue, each 0 to 255. The `Canvas` uses the same format,
//! so the frame copies with no conversion.
//!
//! Device scale factor. The window size from `winit` is in physical pixels (the dots of
//! the display). Layout positions and font sizes are in logical pixels. On a Retina
//! display one logical pixel is two physical pixels, so we multiply by the scale factor.
//! A logical pixel is also called a CSS pixel. The canvas is in physical pixels, so
//! text stays sharp.
//!
//! Redraw requests. The program does not draw at once after a change. It asks for a
//! redraw, and the operating system sends a `RedrawRequested` event when it is time to
//! draw. Many changes before that event give only one redraw.
//!
//! Layout. The layout depends on the window width. The app keeps the last layout, and lays
//! out the page again only when the width changes. There is no scrolling, so the text
//! below the bottom edge is not visible.
//!
//! Screenshots. `render` draws one frame into a canvas and does not use the window. So the
//! `--screenshot` option can draw a frame on a machine with no display.

use std::num::NonZeroU32;
use std::rc::Rc;

use softbuffer::{Context, Surface};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::WindowEvent;
use winit::event_loop::ActiveEventLoop;
use winit::window::{Window, WindowId};

use crate::canvas::{BLACK, Canvas, Fonts, WHITE};
use crate::layout::{LayoutBox, layout_document};
use crate::style::StyledNode;

/// Window size in logical pixels.
/// A logical pixel is a CSS pixel. On a Retina display the window is 2048 by 1536
/// physical pixels.
pub const WINDOW_WIDTH: f64 = 1024.0;
/// Window height in logical pixels. See `WINDOW_WIDTH`.
pub const WINDOW_HEIGHT: f64 = 768.0;

/// Objects that exist only while the window is open.
struct WindowState {
    /// The native window. `Rc` lets the context and the surface share it.
    window: Rc<Window>,
    // The surface uses the context, so we keep the context alive here.
    /// The connection between `softbuffer` and the display system.
    _context: Context<Rc<Window>>,
    /// The frame buffer of the window. `redraw` writes the pixels of each frame into it.
    surface: Surface<Rc<Window>, Rc<Window>>,
}

/// The application: the style tree, the fonts, and the window state. `winit` calls its
/// `ApplicationHandler` methods for each event.
///
/// The app borrows the style tree, which lives in `main`. The lifetime `'a` makes sure that
/// the style tree lives as long as the app.
pub struct App<'a> {
    /// The text for the title bar of the window.
    title: String,
    /// The style tree of the page. Layout reads it.
    styled: &'a StyledNode<'a>,
    /// The four font faces. Layout measures the text with them, and `render` draws it.
    fonts: Fonts,
    /// The last layout. Layout depends on the window width, so a resize makes a new layout.
    layout: Option<LayoutBox>,
    /// `None` before `resumed` creates the window.
    state: Option<WindowState>,
}

impl<'a> App<'a> {
    /// Makes the app. The window does not exist yet: `resumed` makes it when the event
    /// loop starts.
    pub fn new(title: String, styled: &'a StyledNode<'a>, fonts: Fonts) -> App<'a> {
        App {
            title,
            styled,
            fonts,
            layout: None,
            state: None,
        }
    }

    /// Renders one frame and shows it in the window. Called for `RedrawRequested`.
    /// Errors from `softbuffer` go to stderr. The next redraw tries again.
    fn redraw(&mut self) {
        let Some(state) = &mut self.state else { return };
        // `inner_size` is the drawing area without the title bar, in physical pixels.
        let size = state.window.inner_size();
        // `softbuffer` needs a size that is not zero. A minimized window has size zero.
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
            return; // The window is minimized.
        };
        // The scale factor is physical pixels per CSS pixel: 2.0 on a Retina display.
        // It can change when the window moves to another display.
        let scale = state.window.scale_factor() as f32;

        // The viewport width in CSS pixels.
        let viewport_width = size.width as f32 / scale;
        // Use the last layout if the width did not change. Otherwise lay out the page again
        // for the new width. `take` moves the layout out of `self.layout`.
        let layout = match self.layout.take() {
            Some(layout) if layout.content.width == viewport_width => layout,
            _ => layout_document(self.styled, &mut self.fonts, viewport_width),
        };
        // Draw the frame into a canvas with the size of the window.
        let canvas = render(
            &mut self.fonts,
            &layout,
            size.width as usize,
            size.height as usize,
            scale,
        );
        // Keep the layout for the next frame.
        self.layout = Some(layout);

        // Make the frame buffer the same size as the window, and so the same size as
        // the canvas. `copy_from_slice` below panics if the two sizes differ.
        if let Err(e) = state.surface.resize(w, h) {
            eprintln!("cannot resize surface: {e}");
            return;
        }
        let mut buffer = match state.surface.buffer_mut() {
            Ok(b) => b,
            Err(e) => {
                eprintln!("cannot get pixel buffer: {e}");
                return;
            }
        };
        // The canvas and the buffer both use 0x00RRGGBB, so one copy is enough.
        buffer.copy_from_slice(&canvas.pixels);
        // `present` gives the buffer to the window system, which shows it on screen.
        if let Err(e) = buffer.present() {
            eprintln!("cannot show pixel buffer: {e}");
        }
    }
}

impl ApplicationHandler for App<'_> {
    /// The app can show windows now. On macOS this occurs one time, at start.
    /// Creates the window, the `softbuffer` context, and the surface.
    /// Panics if the operating system cannot create them, because the app cannot run.
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        // On some systems (Android) `resumed` can occur again. Keep the first window.
        if self.state.is_some() {
            return;
        }
        // `LogicalSize` is in CSS pixels. winit multiplies it by the scale factor.
        let attributes = Window::default_attributes()
            .with_title(format!("Toy Browser — {}", self.title))
            .with_inner_size(LogicalSize::new(WINDOW_WIDTH, WINDOW_HEIGHT));
        let window = Rc::new(
            event_loop
                .create_window(attributes)
                .expect("cannot create window"),
        );
        // The context connects to the display system. The surface is the frame buffer
        // of one window in that context.
        let context = Context::new(window.clone()).expect("cannot create softbuffer context");
        let surface = Surface::new(&context, window.clone()).expect("cannot create surface");
        self.state = Some(WindowState {
            window,
            _context: context,
            surface,
        });
    }

    /// Handles one event for the window. `winit` calls this from the event loop.
    /// A change of size asks for a redraw. A redraw request draws a new frame.
    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            // The user clicked the close button. Stop the event loop, so `run_app` returns.
            WindowEvent::CloseRequested => event_loop.exit(),
            // A new size or a new scale factor needs a new frame of a different size.
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                // Ask for a redraw. The `RedrawRequested` event comes later.
                if let Some(state) = &self.state {
                    state.window.request_redraw();
                }
            }
            // The operating system asks for a new frame: after a redraw request, when the
            // window first shows, or when a hidden part of the window shows again.
            WindowEvent::RedrawRequested => self.redraw(),
            // Ignore all other events, for example focus changes.
            _ => {}
        }
    }
}

/// Draws one frame of the page into a new canvas.
///
/// `width` and `height` are in physical pixels. `scale` is the number of physical pixels in one
/// CSS pixel (2 on a Retina display). This function does not use a window, so the
/// `--screenshot` option can use it too.
///
/// This step draws only the text, in black. A later step adds colors, backgrounds, and borders.
pub fn render(
    fonts: &mut Fonts,
    layout: &LayoutBox,
    width: usize,
    height: usize,
    scale: f32,
) -> Canvas {
    // A new canvas with the size of the frame, in physical pixels.
    let mut canvas = Canvas::new(width, height);
    // Start the frame with a white background.
    canvas.clear(WHITE);
    // Draw the text of each box, from the root of the layout tree down.
    draw_box(&mut canvas, fonts, layout, scale);
    canvas
}

/// Draws the text of the box `b` and of its descendants, in black.
///
/// Layout positions and font sizes are in CSS pixels. This function multiplies them by
/// `scale` to get physical pixels.
fn draw_box(canvas: &mut Canvas, fonts: &mut Fonts, b: &LayoutBox, scale: f32) {
    for line in &b.lines {
        // No scrolling yet, so lines below the window are not drawn.
        if line.rect.y * scale > canvas.height as f32 {
            return;
        }
        for f in &line.fragments {
            // Each fragment uses the face of its font: regular, bold, italic, or bold italic.
            let font = fonts.get(f.font.bold, f.font.italic);
            // Multiply the CSS pixel values by the scale to get physical pixels.
            canvas.draw_text(
                font,
                f.x * scale,
                f.y * scale,
                &f.text,
                f.font.size * scale,
                BLACK,
            );
        }
    }
    for child in &b.children {
        draw_box(canvas, fonts, child, scale);
    }
}
