//! The native window.
//!
//! `winit` opens a macOS window and sends us events: the window changed size, the
//! window must be drawn again, the mouse moved, a key was pressed. This module turns
//! those events into calls on the `Browser`, and copies each rendered frame to the
//! window with `softbuffer`.
//!
//! ```text
//! operating system ──events──> winit event loop ──> App::window_event ──> Browser
//! window <──present── softbuffer surface <──copy── Canvas pixels <──render──┘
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
//! Device scale factor. Positions from `winit` are in physical pixels. On a Retina
//! display one CSS pixel is two physical pixels, so we divide by the scale factor.
//! The canvas is in physical pixels, so text and edges stay sharp.
//!
//! Redraw requests. The program does not draw at once after a change. It asks for a
//! redraw, and the operating system sends a `RedrawRequested` event when it is time to
//! draw. Many changes before that event give only one redraw.
//!
//! Cursor icons. When the mouse is over a link, the cursor becomes a hand. Over text,
//! it becomes an I-beam. The browser does a hit test to find what is at the mouse.
//!
//! Keyboard modifiers. Cmd, Shift, Option, and Control are "modifiers". `winit` sends
//! their state in a separate event, so the app keeps the last state and reads it when
//! a key arrives.
//!
//! Keys:
//! - Cmd+L: edit the address. Enter: load it. Escape: stop editing.
//! - Cmd+[ and Cmd+]: back and forward. Cmd+R: reload.
//! - Arrow up and down, Page Up and Page Down, Space, Home, End: scroll.

use std::num::NonZeroU32;
use std::rc::Rc;

use softbuffer::{Context, Surface};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{CursorIcon, Window, WindowId};

use crate::browser::{Browser, Hover};

/// Window size in logical pixels.
/// A logical pixel is a CSS pixel. On a Retina display the window is 2048 by 1536
/// physical pixels.
pub const WINDOW_WIDTH: f64 = 1024.0;
/// Window height in logical pixels. See `WINDOW_WIDTH`.
pub const WINDOW_HEIGHT: f64 = 768.0;
/// The distance that one step of a mouse wheel or one arrow key scrolls, in CSS pixels.
const SCROLL_STEP: f32 = 40.0;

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

/// The application: the browser plus the window state. `winit` calls its
/// `ApplicationHandler` methods for each event.
pub struct App {
    /// The browser: pages, history, address bar, and rendering.
    browser: Browser,
    /// `None` before `resumed` creates the window.
    state: Option<WindowState>,
    /// The modifier keys (Cmd, Shift, Option, Control) that are down now.
    modifiers: ModifiersState,
    /// The last mouse position, in CSS pixels.
    /// A click event has no position, so the click uses this value.
    mouse: (f32, f32),
    /// What the mouse is over now. The cursor icon changes only when this changes.
    hover: Hover,
    /// The page title in the window title bar. The title changes only when a page loads.
    title: Option<String>,
}

impl App {
    /// Makes an app for `browser`. The window does not exist yet: `resumed` creates it.
    pub fn new(browser: Browser) -> App {
        App {
            browser,
            state: None,
            modifiers: ModifiersState::empty(),
            mouse: (0.0, 0.0),
            hover: Hover::Nothing,
            title: None,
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
        let canvas = self
            .browser
            .render(size.width as usize, size.height as usize, scale);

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

    /// Draws again, and shows the page title in the window title bar.
    ///
    /// Call this after each change to the browser state. It does not draw at once: it
    /// asks `winit` for a `RedrawRequested` event.
    fn changed(&mut self) {
        if let Some(state) = &self.state {
            // Set the title only when it changes. A call to the window system costs time.
            if self.title.as_deref() != Some(self.browser.title()) {
                self.title = Some(self.browser.title().to_string());
                state
                    .window
                    .set_title(&format!("Toy Browser — {}", self.browser.title()));
            }
            state.window.request_redraw();
        }
    }

    /// Returns the device scale factor: physical pixels per CSS pixel. Returns 1.0 when
    /// there is no window yet.
    fn scale(&self) -> f32 {
        self.state
            .as_ref()
            .map_or(1.0, |s| s.window.scale_factor() as f32)
    }

    /// Handles one key press: a Cmd shortcut, a key for the address bar, or a scroll key.
    /// Keys that do nothing return early, so they do not cause a redraw.
    fn key(&mut self, event: &KeyEvent) {
        let browser = &mut self.browser;
        // The logical key is the key after the keyboard layout applies: "[" on a US
        // layout. It is not the physical position of the key.
        let key = event.logical_key.as_ref();

        // `super_key` is the Cmd key on macOS (the Windows key on other systems).
        if self.modifiers.super_key() {
            match key {
                Key::Character("l") => browser.address.focus(),
                Key::Character("[") => browser.back(),
                Key::Character("]") => browser.forward(),
                Key::Character("r") => browser.reload(),
                _ => return,
            }
        } else if browser.address.focused {
            match key {
                Key::Named(NamedKey::Enter) => browser.submit_address(),
                Key::Named(NamedKey::Escape) => browser.cancel_address(),
                Key::Named(NamedKey::Backspace) => browser.address.backspace(),
                // `event.text` is the text that the key types, with Shift applied: "A",
                // not "a". Some keys type control characters (Tab, Delete). Ignore them.
                _ => match &event.text {
                    Some(text) if !text.chars().any(char::is_control) => {
                        browser.address.insert(text);
                    }
                    _ => return,
                },
            }
        } else {
            // One "page" is 90% of the viewport. The 10% that stays on screen lets the
            // reader find the place where they stopped.
            let page = browser.viewport_height() * 0.9;
            // `f32::MIN` and `f32::MAX` scroll to the top and the bottom. `scroll_by`
            // clamps the result to the page.
            let dy = match key {
                Key::Named(NamedKey::ArrowDown) => SCROLL_STEP,
                Key::Named(NamedKey::ArrowUp) => -SCROLL_STEP,
                Key::Named(NamedKey::PageDown | NamedKey::Space) => page,
                Key::Named(NamedKey::PageUp) => -page,
                Key::Named(NamedKey::Home) => f32::MIN,
                Key::Named(NamedKey::End) => f32::MAX,
                _ => return,
            };
            browser.scroll_by(dy);
        }
        self.changed();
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
            .with_title(format!("Toy Browser — {}", self.browser.title()))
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
    /// Each branch updates the browser and asks for a redraw if the screen changes.
    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            // The user clicked the close button. Stop the event loop, so `run_app` returns.
            WindowEvent::CloseRequested => event_loop.exit(),
            // The operating system asks for a new frame: after a redraw request, when the
            // window first shows, or when a hidden part of the window shows again.
            WindowEvent::RedrawRequested => self.redraw(),
            // A new size or a new scale factor needs a new frame of a different size.
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => self.changed(),
            WindowEvent::ModifiersChanged(modifiers) => self.modifiers = modifiers.state(),
            // A held key repeats with more `Pressed` events. `Released` does nothing here.
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                self.key(&event);
            }
            WindowEvent::MouseWheel { delta, .. } => {
                // winit gives a positive y when the content must move down (scroll up).
                // A mouse wheel gives lines. A trackpad gives physical pixels, so divide
                // by the scale factor to get CSS pixels.
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, y) => -y * SCROLL_STEP,
                    MouseScrollDelta::PixelDelta(p) => -(p.y as f32) / self.scale(),
                };
                self.browser.scroll_by(dy);
                self.changed();
            }
            WindowEvent::CursorMoved { position, .. } => {
                // `position` is in physical pixels. Layout boxes are in CSS pixels.
                let scale = self.scale();
                self.mouse = (position.x as f32 / scale, position.y as f32 / scale);
                // Hit test: find what is under the mouse.
                let hover = self.browser.hover(self.mouse.0, self.mouse.1);
                // Change the cursor icon only when the hover target changes.
                if hover != self.hover
                    && let Some(state) = &self.state
                {
                    state.window.set_cursor(match hover {
                        Hover::Clickable => CursorIcon::Pointer,
                        Hover::Text => CursorIcon::Text,
                        Hover::Nothing => CursorIcon::Default,
                    });
                }
                self.hover = hover;
            }
            // A left click at the last mouse position. The event itself has no position.
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                self.browser.click(self.mouse.0, self.mouse.1);
                self.changed();
            }
            // Ignore all other events, for example focus changes.
            _ => {}
        }
    }
}
