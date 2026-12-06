//! The native window.
//!
//! `winit` opens a macOS window and sends us events: the window changed size, the
//! window must be drawn again, the user closed the window. This module draws the page
//! text into a `Canvas` for each frame, and copies the frame to the window with
//! `softbuffer`.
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
//! the display). Sizes in this module, such as the font size, are in logical pixels.
//! On a Retina display one logical pixel is two physical pixels, so we multiply by the
//! scale factor. A logical pixel is also called a CSS pixel. The canvas is in physical
//! pixels, so text stays sharp.
//!
//! Redraw requests. The program does not draw at once after a change. It asks for a
//! redraw, and the operating system sends a `RedrawRequested` event when it is time to
//! draw. Many changes before that event give only one redraw.
//!
//! Line wrapping. The text has long lines, and the window has a fixed width. `wrap`
//! breaks each line at spaces, so that each line fits in the window. There is no
//! scrolling, so the lines below the bottom edge are not visible.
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

use crate::canvas::{BLACK, Canvas, Font, WHITE};

/// Window size in logical pixels.
/// A logical pixel is a CSS pixel. On a Retina display the window is 2048 by 1536
/// physical pixels.
pub const WINDOW_WIDTH: f64 = 1024.0;
/// Window height in logical pixels. See `WINDOW_WIDTH`.
pub const WINDOW_HEIGHT: f64 = 768.0;
/// The font size of the text, in logical pixels.
const FONT_SIZE: f32 = 14.0;
/// Space between the window edge and the text, in logical pixels.
const MARGIN: f32 = 8.0;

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

/// The application: the text to show plus the window state. `winit` calls its
/// `ApplicationHandler` methods for each event.
pub struct App {
    /// The text for the title bar of the window.
    title: String,
    /// The text that the window shows. A `\n` starts a new line.
    text: String,
    /// The font for the text. `wrap` and `Canvas::draw_text` use it.
    font: Font,
    /// `None` before `resumed` creates the window.
    state: Option<WindowState>,
}

impl App {
    /// Makes the app. The window does not exist yet: `resumed` makes it when the event
    /// loop starts.
    pub fn new(title: String, text: String, font: Font) -> App {
        App {
            title,
            text,
            font,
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
        // Draw the frame into a canvas with the size of the window.
        let canvas = render(
            &mut self.font,
            &self.text,
            size.width as usize,
            size.height as usize,
            scale,
        );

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

impl ApplicationHandler for App {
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
/// logical pixel (2 on a Retina display). This function does not use a window, so the
/// `--screenshot` option can use it too.
pub fn render(font: &mut Font, text: &str, width: usize, height: usize, scale: f32) -> Canvas {
    // A new canvas with the size of the frame, in physical pixels.
    let mut canvas = Canvas::new(width, height);
    // Start the frame with a white background.
    canvas.clear(WHITE);

    // The font size and the margin are in logical pixels. Multiply them by the scale
    // factor to get physical pixels, so the text has the same visible size on each display.
    let font_size = FONT_SIZE * scale;
    let margin = MARGIN * scale;
    // A line can use the width of the canvas minus a margin on each side.
    let max_width = canvas.width as f32 - 2.0 * margin;
    // The distance from the top of one line to the top of the next line.
    let line_height = font.line_height(font_size);

    // `y` is the top of the next line, in physical pixels. The first line starts below
    // the top margin.
    let mut y = margin;
    // Break the text into lines that fit, and draw them from top to bottom.
    for line in wrap(font, text, font_size, max_width) {
        if y > canvas.height as f32 {
            break; // No scrolling yet, so lines below the window are not drawn.
        }
        // `(margin, y)` is the top-left corner of the line. Then move `y` down by one line.
        canvas.draw_text(font, margin, y, &line, font_size, BLACK);
        y += line_height;
    }
    canvas
}

/// Splits `text` into lines that fit in `max_width` pixels at font size `size`.
///
/// Each `\n` starts a new line. In a line, we add words until the next word
/// does not fit. A word that is wider than `max_width` gets its own line.
///
/// ```text
/// "aaa bbb ccc", max_width = width of "aaa bbb"  ->  ["aaa bbb", "ccc"]
/// ```
///
/// This is greedy line breaking: each line takes as many words as fit. Real browsers
/// also break at hyphens and between CJK characters, and follow the Unicode line
/// breaking rules (UAX #14).
fn wrap(font: &mut Font, text: &str, size: f32, max_width: f32) -> Vec<String> {
    // The width of one space. One space separates two words in a line.
    let space = font.measure(" ", size);
    let mut lines = Vec::new();
    // A font has no visible glyph for a tab, so each tab becomes four spaces.
    // `lines` splits at each "\n" and removes a "\r" before it.
    for source_line in text.replace('\t', "    ").lines() {
        // The line that we fill now, and its width in pixels.
        let mut line = String::new();
        let mut width = 0.0;
        // Split at each space. Two spaces in a row give an empty word, so the line keeps
        // both spaces.
        for word in source_line.split(' ') {
            let word_width = font.measure(word, size);
            // The word does not fit after a space, so end this line and start a new one.
            // `take` moves the line out and leaves an empty `String`. A word on an empty line
            // always stays, so a very wide word gets its own line.
            if !line.is_empty() && width + space + word_width > max_width {
                lines.push(std::mem::take(&mut line));
                width = 0.0;
            }
            // Put one space between this word and the word before it.
            if !line.is_empty() {
                line.push(' ');
                width += space;
            }
            line.push_str(word);
            width += word_width;
        }
        // The end of a source line also ends the wrapped line. An empty source line gives
        // an empty line, so blank lines in the text stay.
        lines.push(line);
    }
    lines
}
