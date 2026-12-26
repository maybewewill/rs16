use super::*;
use cs_client::camera::Camera;
use cs_client::launcher::check_folder;
use cs_client::render::{RenderSettings, Renderer, SceneDynamicData};
use std::path::{Path, PathBuf};

fn display() -> Display {
    Display {
        desktop: Some((1920, 1080)),
        modes: vec![(1024, 768, 60_000), (1920, 1080, 144_000)],
    }
}

/// A launcher without a window.
struct Stage {
    ctx: egui::Context,
    ui: LauncherUi,
    scale: f32,
    time: f64,
    textures: egui::TexturesDelta,
    /// When egui wants the next frame by itself.
    next_frame: std::time::Duration,
}

impl Stage {
    fn new(scale: f32) -> Self {
        let ctx = egui::Context::default();
        let mut ui = LauncherUi::new(&ctx, Options::default(), display());
        ui.folder = Folder::Bad("Choose the folder of your Counter-Strike 1.6.".into());
        Self {
            ctx,
            ui,
            scale,
            time: 0.0,
            textures: Default::default(),
            next_frame: Default::default(),
        }
    }

    fn frame(&mut self, events: Vec<egui::Event>) -> (Option<Action>, Vec<egui::ClippedPrimitive>) {
        self.time += 0.05;
        let size = Vec2::new(SIZE[0] * self.scale, SIZE[1] * self.scale);
        self.ctx.begin_pass(egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            time: Some(self.time),
            events,
            ..Default::default()
        });
        let action = self.ui.draw(&self.ctx, self.scale);
        let output = self.ctx.end_pass();
        self.next_frame = output.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
        self.textures.append(output.textures_delta);
        (action, self.ctx.tessellate(output.shapes, 1.0))
    }

    /// Clicks at a point given for 100 %.
    fn click(&mut self, x: f32, y: f32) -> Option<Action> {
        let pos = Pos2::new(x * self.scale, y * self.scale);
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        self.frame(vec![egui::Event::PointerMoved(pos)]);
        let down = self.frame(vec![button(true)]).0;
        self.frame(vec![button(false)]).0.or(down)
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        // egui panics when textures nobody has used are dropped.
        self.textures.clear();
    }
}

struct Game(PathBuf);

impl Game {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("cs16_{name}_{}", std::process::id()));
        for dir in ["cstrike/maps", "valve"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        for map in ["cs_office", "de_dust2"] {
            std::fs::write(root.join(format!("cstrike/maps/{map}.bsp")), b"x").unwrap();
        }
        Self(root)
    }

    fn check(&self) -> Result<GameFolder, String> {
        check_folder(self.0.to_str().unwrap())
    }
}

impl Drop for Game {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const PLAY: (f32, f32) = (456.0, 390.0);

#[test]
fn play_needs_a_good_folder() {
    let game = Game::new("launcher_play");
    for scale in [1.0, 1.5] {
        let mut stage = Stage::new(scale);
        assert_eq!(stage.click(PLAY.0, PLAY.1), None);
        stage.ui.set_folder(&stage.ctx.clone(), game.check());
        assert_eq!(stage.click(PLAY.0, PLAY.1), Some(Action::Play));
        assert_eq!(stage.ui.options.folder, game.0.to_str().unwrap());
        stage.ui.game_runs = true;
        assert_eq!(stage.click(PLAY.0, PLAY.1), None);
    }
}

#[test]
fn the_window_can_be_used_with_the_mouse() {
    let game = Game::new("launcher_mouse");
    let mut stage = Stage::new(1.0);
    stage.ui.set_folder(&stage.ctx.clone(), game.check());
    assert_eq!(stage.click(568.0, 126.0), Some(Action::Browse));
    assert_eq!(stage.click(603.0, 17.0), Some(Action::Minimize));
    assert_eq!(stage.click(624.0, 17.0), Some(Action::Close));
    assert_eq!(stage.click(568.0, 390.0), Some(Action::Close));

    stage.click(336.0, 274.0);
    stage.click(26.0, 390.0);
    assert!(stage.ui.options.console && stage.ui.options.keep_open);

    // The third line of the maps is the second map; bots can be chosen only with a map.
    let bots = stage.ui.options.bots;
    stage.click(520.0, 244.0);
    stage.frame(Vec::new());
    stage.click(520.0, 275.0);
    assert_eq!(stage.ui.options.bots, bots);
    stage.ui.options.console = true;
    stage.click(520.0, 212.0);
    stage.frame(Vec::new());
    stage.click(520.0, 225.0 + 2.5 * 19.0);
    assert_eq!(stage.ui.options.map.as_deref(), Some("de_dust2"));

    // A folder without this map goes back to the main menu.
    std::fs::remove_file(game.0.join("cstrike/maps/de_dust2.bsp")).unwrap();
    stage.ui.set_folder(&stage.ctx.clone(), game.check());
    assert_eq!(stage.ui.options.map, None);
}

#[test]
fn a_typed_path_is_checked_and_not_changed_under_the_hands() {
    let game = Game::new("launcher_typing");
    let mut stage = Stage::new(1.0);
    stage.click(200.0, 126.0);
    let typed = format!("{}/cstrike", game.0.display());
    let action = stage.frame(vec![egui::Event::Text(typed.clone())]).0;
    assert_eq!(action, Some(Action::CheckFolder));
    stage
        .ui
        .set_folder(&stage.ctx.clone(), check_folder(&typed));
    stage.frame(Vec::new());
    assert_eq!(stage.ui.options.folder, typed);
    stage.click(400.0, 60.0);
    stage.frame(Vec::new());
    assert_eq!(stage.ui.options.folder, game.0.to_str().unwrap());
}

#[test]
fn an_idle_window_asks_for_no_frames() {
    let mut stage = Stage::new(1.0);
    for _ in 0..5 {
        stage.frame(Vec::new());
    }
    assert_eq!(stage.next_frame, std::time::Duration::MAX);
}

#[test]
fn enter_starts_the_game_but_not_out_of_a_field() {
    let game = Game::new("launcher_enter");
    let mut stage = Stage::new(1.0);
    stage.ui.set_folder(&stage.ctx.clone(), game.check());
    let enter = || {
        vec![egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        }]
    };
    stage.click(200.0, 326.0);
    stage.frame(vec![egui::Event::Text("-dev".into())]);
    assert_eq!(stage.ui.options.extra, "-dev");
    assert_eq!(stage.frame(enter()).0, None);
    assert_eq!(stage.frame(enter()).0, Some(Action::Play));
}

#[test]
fn a_message_blocks_the_window_until_it_is_read() {
    let game = Game::new("launcher_message");
    let mut stage = Stage::new(1.0);
    stage.ui.set_folder(&stage.ctx.clone(), game.check());
    stage.ui.problem = Some(Problem {
        title: "The game did not start",
        text: "Why".into(),
    });
    assert_eq!(stage.click(PLAY.0, PLAY.1), None);
    assert_eq!(stage.click(568.0, 126.0), None);
    stage.click(320.0, 276.0);
    assert!(stage.ui.problem.is_none());
    assert_eq!(stage.click(PLAY.0, PLAY.1), Some(Action::Play));
}

fn picture(stage: &mut Stage, file: &Path) {
    // The first frame asks for the glyphs, the second has them all.
    stage.frame(Vec::new());
    let (_, jobs) = stage.frame(Vec::new());
    let size = |side: f32| (side * stage.scale).round() as u32;
    let _gpu = cs_client::render::headless_gpu_test_lock();
    let mut renderer = Renderer::new_headless(size(SIZE[0]), size(SIZE[1])).expect("GPU");
    renderer
        .render_frame(
            &Camera::default(),
            &RenderSettings::default(),
            &SceneDynamicData::default(),
            std::mem::take(&mut stage.textures),
            &jobs,
            1.0,
            Some(file),
        )
        .expect("picture");
}

/// Draws the states of the window into the folder `CS16_LAUNCHER_PICTURES`, with the game of
/// `CS16_GAMEDIR`. The pictures show files of the original: keep them out of the repository.
#[test]
#[ignore = "draws pictures for the eye"]
fn pictures() {
    let out = PathBuf::from(std::env::var_os("CS16_LAUNCHER_PICTURES").expect("a folder"));
    let real = std::env::var("CS16_GAMEDIR").expect("a game");
    std::fs::create_dir_all(&out).unwrap();
    for scale in [1.0, 1.5] {
        let good = || {
            let mut stage = Stage::new(scale);
            stage.ui.options.folder.clone_from(&real);
            stage.ui.found = vec![real.clone(), r"D:\Games\Half-Life".into()];
            stage.ui.set_folder(&stage.ctx.clone(), check_folder(&real));
            stage
        };
        let save = |stage: &mut Stage, name: &str| {
            picture(
                stage,
                &out.join(format!("{name}_{}.png", (scale * 100.0) as u32)),
            );
        };

        let mut stage = Stage::new(scale);
        stage.ui.folder =
            Folder::Bad("The game was not found by itself. Choose its folder with Browse.".into());
        save(&mut stage, "1_nothing_found");

        let mut stage = good();
        stage.ui.options.map = Some("de_dust2".into());
        stage.ui.options.console = true;
        save(&mut stage, "2_good");

        let mut stage = Stage::new(scale);
        stage.ui.options.folder = r"D:\Игры\Моя старая папка\ゲーム".into();
        stage.ui.folder =
            Folder::Bad("No cstrike folder here. Choose the folder with hl.exe in it.".into());
        save(&mut stage, "3_wrong_folder");

        let mut stage = good();
        stage.ui.problem = Some(Problem {
            title: "The game did not start",
            text: "cs-client.exe is missing. It must lie next to the launcher, in\nD:\\Games\\rs16"
                .into(),
        });
        save(&mut stage, "4_client_missing");

        let mut stage = good();
        stage.click(520.0, 212.0);
        save(&mut stage, "5_maps_open");

        let mut stage = good();
        stage.click(497.0, 126.0);
        save(&mut stage, "6_folders_open");

        let mut stage = Stage::new(scale);
        stage.click(200.0, 126.0);
        let long = format!(r"D:\{}\Half-Life", r"A long folder name\".repeat(8));
        stage.frame(vec![egui::Event::Text(long)]);
        save(&mut stage, "7_long_path");

        let mut stage = good();
        stage.ui.game_runs = true;
        save(&mut stage, "8_running");
    }
}
