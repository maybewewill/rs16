//! `restrike`: picks the folder of the original and starts `cs-client` with it.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod ui;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use cs_client::camera::Camera;
use cs_client::launcher::{
    Display, GameFolder, Options, RunningClient, check_folder, client_args, client_path,
    settings_dir,
};
use cs_client::render::{RenderSettings, Renderer, SceneDynamicData};
use cs_client::window_events::LastCursor;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::{Icon, Window, WindowId};

use ui::{Action, Folder, LauncherUi, Problem, SIZE, TITLE};

/// A client that lives this long has started.
const START_TIME: Duration = Duration::from_secs(5);
const WATCH_INTERVAL: Duration = Duration::from_millis(100);
/// Typing a path starts no check of its own for every letter.
const TYPING_PAUSE: Duration = Duration::from_millis(150);

/// What the threads report.
enum Event {
    Found(Vec<String>),
    Checked(u64, Box<Result<GameFolder, String>>),
    Picked(Option<PathBuf>),
}

fn main() {
    if let Err(why) = run() {
        eprintln!("error: {why}");
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title(TITLE)
            .set_description(why)
            .show();
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let event_loop = EventLoop::<Event>::with_user_event()
        .build()
        .map_err(|e| e.to_string())?;
    let mut app = App::new(event_loop.create_proxy())?;
    event_loop.run_app(&mut app).map_err(|e| e.to_string())?;
    app.failed.map_or(Ok(()), Err)
}

struct Running {
    client: RunningClient,
    since: Instant,
}

struct Screen {
    window: Arc<Window>,
    renderer: Box<Renderer>,
    ctx: egui::Context,
    input: egui_winit::State,
    cursor: LastCursor,
    ui: LauncherUi,
}

struct App {
    proxy: EventLoopProxy<Event>,
    /// The settings, the client's own `config.cfg` and its log go here.
    dir: PathBuf,
    client: PathBuf,
    screen: Option<Screen>,
    /// The number of the last check asked for; older answers are dropped.
    check: Arc<AtomicU64>,
    running: Option<Running>,
    picking: bool,
    redraw_at: Option<Instant>,
    failed: Option<String>,
}

impl App {
    fn new(proxy: EventLoopProxy<Event>) -> Result<Self, String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
        Ok(Self {
            proxy,
            dir: settings_dir(&cwd, cs_vfs::xdg_config_dir()),
            client: client_path(exe.parent().unwrap_or(&cwd)),
            screen: None,
            check: Arc::default(),
            running: None,
            picking: false,
            redraw_at: None,
            failed: None,
        })
    }

    fn open_window(&mut self, event_loop: &ActiveEventLoop) -> Result<(), String> {
        let attributes = Window::default_attributes()
            .with_title(TITLE)
            .with_inner_size(LogicalSize::new(SIZE[0], SIZE[1]))
            .with_decorations(false)
            .with_resizable(false)
            .with_visible(false)
            .with_window_icon(window_icon());
        #[cfg(windows)]
        let attributes = {
            use winit::platform::windows::WindowAttributesExtWindows;
            attributes.with_undecorated_shadow(true)
        };
        let window = Arc::new(
            event_loop
                .create_window(attributes)
                .map_err(|e| format!("The window could not be opened: {e}"))?,
        );
        // The client opens its full screen on this monitor too.
        let monitor = event_loop
            .primary_monitor()
            .or_else(|| event_loop.available_monitors().next());
        let mut display = Display::default();
        if let Some(monitor) = &monitor {
            let (size, at) = (monitor.size(), monitor.position());
            display.desktop = Some((size.width, size.height));
            display.modes = monitor
                .video_modes()
                .map(|m| (m.size().width, m.size().height, m.refresh_rate_millihertz()))
                .collect();
            let own = window.outer_size();
            window.set_outer_position(PhysicalPosition::new(
                at.x + (size.width.saturating_sub(own.width) / 2) as i32,
                at.y + (size.height.saturating_sub(own.height) / 2) as i32,
            ));
        }

        let mut renderer = Renderer::new_for_window(Arc::clone(&window), "auto")?;
        renderer.sync_swapchain_latency(true);
        let ctx = egui::Context::default();
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
        let input = egui_winit::State::new(
            ctx.clone(),
            egui::ViewportId::ROOT,
            &window,
            None,
            None,
            None,
        );
        let options = Options::load(&self.dir);
        let known = !options.folder.is_empty();
        let mut ui = LauncherUi::new(&ctx, options, display);
        if known {
            ui.folder = Folder::Checking;
        }
        self.screen = Some(Screen {
            window,
            renderer,
            ctx,
            input,
            cursor: LastCursor::default(),
            ui,
        });
        if known {
            self.check_folder(Duration::ZERO);
        }
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let found = cs_platform::xdg::discover_steam_half_life_dirs()
                .iter()
                .filter_map(|dir| check_folder(&dir.to_string_lossy()).ok())
                .map(|game| game.root.display().to_string())
                .collect();
            let _ = proxy.send_event(Event::Found(found));
        });
        // The Windows scaling and the letters are only right from the second picture on.
        self.draw(event_loop);
        self.draw(event_loop);
        if let Some(screen) = &self.screen {
            screen.window.set_visible(true);
        }
        Ok(())
    }

    /// Checks the folder in the field on a thread of its own: a disk can be slow.
    fn check_folder(&mut self, pause: Duration) {
        let Some(screen) = &mut self.screen else {
            return;
        };
        screen.ui.folder = Folder::Checking;
        let folder = screen.ui.options.folder.clone();
        let number = self.check.fetch_add(1, Ordering::Relaxed) + 1;
        let (last, proxy) = (Arc::clone(&self.check), self.proxy.clone());
        std::thread::spawn(move || {
            std::thread::sleep(pause);
            if last.load(Ordering::Relaxed) == number {
                let result = Box::new(check_folder(&folder));
                let _ = proxy.send_event(Event::Checked(number, result));
            }
        });
    }

    fn take_folder(&mut self, folder: String) {
        if let Some(screen) = &mut self.screen {
            screen.ui.options.folder = folder;
            // The field gives up the focus, so that it can show the corrected path.
            screen.ctx.memory_mut(|m| {
                if let Some(id) = m.focused() {
                    m.surrender_focus(id);
                }
            });
        }
        self.check_folder(Duration::ZERO);
    }

    fn browse(&mut self) {
        let Some(screen) = self.screen.as_ref().filter(|_| !self.picking) else {
            return;
        };
        self.picking = true;
        let mut dialog = rfd::AsyncFileDialog::new()
            .set_title("Counter-Strike 1.6 folder")
            .set_parent(&*screen.window);
        if let Folder::Good(game) = &screen.ui.folder {
            dialog = dialog.set_directory(&game.root);
        }
        let picked = dialog.pick_folder();
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let folder = pollster::block_on(picked).map(|f| f.path().to_path_buf());
            let _ = proxy.send_event(Event::Picked(folder));
        });
    }

    fn play(&mut self) {
        let Some(screen) = &mut self.screen else {
            return;
        };
        let Folder::Good(game) = &screen.ui.folder else {
            return;
        };
        let args = client_args(&game.root, &screen.ui.options, &screen.ui.display);
        match RunningClient::start(&self.client, &args, &self.dir) {
            Ok(client) => {
                screen.ui.game_runs = true;
                self.running = Some(Running {
                    client,
                    since: Instant::now(),
                });
            }
            Err(text) => {
                screen.ui.problem = Some(Problem {
                    title: "The game did not start",
                    text,
                });
            }
        }
        self.save();
    }

    fn save(&self) {
        if let Some(screen) = &self.screen
            && let Err(e) = screen.ui.options.save(&self.dir)
        {
            eprintln!("The settings could not be saved: {e}");
        }
    }

    fn close(&self, event_loop: &ActiveEventLoop) {
        self.save();
        event_loop.exit();
    }

    /// Looks after the started client. `true` when the launcher has nothing left to do.
    fn watch(&mut self) -> bool {
        let (Some(running), Some(screen)) = (&mut self.running, &mut self.screen) else {
            return false;
        };
        let keep_open = screen.ui.options.keep_open;
        let ended = running.client.poll();
        let done = match ended {
            None => !keep_open && running.since.elapsed() >= START_TIME,
            Some(Ok(())) => !keep_open,
            Some(Err(_)) => false,
        };
        if let Some(result) = ended {
            if let Err(text) = result {
                screen.ui.problem = Some(Problem {
                    title: "The game stopped with an error",
                    text,
                });
            }
            screen.ui.game_runs = false;
            screen.window.request_redraw();
            self.running = None;
        }
        done
    }

    fn draw(&mut self, event_loop: &ActiveEventLoop) {
        let Some(screen) = &mut self.screen else {
            return;
        };
        let size = screen.window.inner_size();
        if size.width == 0 || size.height == 0 {
            return;
        }
        // One point is one pixel, so that text and lines stay sharp at every Windows scaling.
        screen
            .ctx
            .set_zoom_factor(1.0 / screen.window.scale_factor() as f32);
        let input = screen.input.take_egui_input(&screen.window);
        screen.ctx.begin_pass(input);
        let action = screen.ui.draw(&screen.ctx, size.width as f32 / SIZE[0]);
        // Without a click nothing else would make the caret blink.
        if screen.ctx.memory(|m| m.focused().is_some()) {
            screen.ctx.request_repaint_after(Duration::from_millis(250));
        }
        let output = screen.ctx.end_pass();
        self.redraw_at = output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .and_then(|v| Instant::now().checked_add(v.repaint_delay));
        screen
            .input
            .handle_platform_output(&screen.window, output.platform_output);
        let jobs = screen
            .ctx
            .tessellate(output.shapes, output.pixels_per_point);
        screen.renderer.render_frame(
            &Camera::default(),
            &RenderSettings::default(),
            &SceneDynamicData::default(),
            output.textures_delta,
            &jobs,
            output.pixels_per_point,
            None,
        );
        match action {
            Some(Action::CheckFolder) => self.check_folder(TYPING_PAUSE),
            Some(Action::Browse) => self.browse(),
            Some(Action::Play) => self.play(),
            Some(Action::Minimize) => screen.window.set_minimized(true),
            Some(Action::MoveWindow) => {
                let _ = screen.window.drag_window();
            }
            Some(Action::Close) => self.close(event_loop),
            None => return,
        }
        self.redraw();
    }

    fn redraw(&self) {
        if let Some(screen) = &self.screen {
            screen.window.request_redraw();
        }
    }
}

impl ApplicationHandler<Event> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.screen.is_none()
            && let Err(why) = self.open_window(event_loop)
        {
            self.failed = Some(why);
            event_loop.exit();
        }
    }

    fn user_event(&mut self, _event_loop: &ActiveEventLoop, event: Event) {
        let Some(screen) = &mut self.screen else {
            return;
        };
        match event {
            Event::Found(found) => {
                let first = found.first().cloned();
                screen.ui.found = found;
                // A folder the player has chosen or begins to type stays.
                if matches!(screen.ui.folder, Folder::Searching) {
                    match first {
                        Some(folder) => self.take_folder(folder),
                        None => {
                            screen.ui.folder = Folder::Bad(
                                "The game was not found by itself. Choose its folder with Browse."
                                    .into(),
                            );
                        }
                    }
                }
            }
            Event::Checked(number, result) => {
                if number == self.check.load(Ordering::Relaxed) {
                    screen.ui.set_folder(&screen.ctx, *result);
                }
            }
            Event::Picked(folder) => {
                self.picking = false;
                if let Some(folder) = folder {
                    self.take_folder(folder.display().to_string());
                }
            }
        }
        self.redraw();
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(screen) = &mut self.screen else {
            return;
        };
        screen.cursor.watch(&event);
        // egui answers a redraw with the wish for another one.
        if !matches!(event, WindowEvent::RedrawRequested)
            && screen
                .cursor
                .feed(&mut screen.input, &screen.window, &event)
                .repaint
        {
            screen.window.request_redraw();
        }
        match event {
            WindowEvent::RedrawRequested => self.draw(event_loop),
            WindowEvent::Resized(size) => screen.renderer.resize(size.width, size.height),
            WindowEvent::DroppedFile(path) if screen.ui.problem.is_none() => {
                self.take_folder(path.display().to_string());
            }
            WindowEvent::CloseRequested => self.close(event_loop),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.watch() {
            self.close(event_loop);
            return;
        }
        let now = Instant::now();
        if self.redraw_at.is_some_and(|at| at <= now) {
            self.redraw_at = None;
            self.redraw();
        }
        let watch_at = self.running.as_ref().map(|_| now + WATCH_INTERVAL);
        event_loop.set_control_flow(match self.redraw_at.into_iter().chain(watch_at).min() {
            Some(at) => ControlFlow::WaitUntil(at),
            None => ControlFlow::Wait,
        });
    }
}

fn window_icon() -> Option<Icon> {
    let png = include_bytes!("../../../assets/icon-64.png");
    let picture = image::load_from_memory_with_format(png, image::ImageFormat::Png)
        .ok()?
        .into_rgba8();
    let (w, h) = picture.dimensions();
    Icon::from_rgba(picture.into_raw(), w, h).ok()
}
