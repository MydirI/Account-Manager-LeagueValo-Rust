use crate::riot::{self, Game};
use crate::storage::{self, Profile, RankData};
use crate::opgg;
use eframe::egui::{
    self, Align2, Color32, ColorImage, Context, FontFamily, FontId, Id, Key, Pos2, Rect, Rounding,
    Sense, Stroke, TextureHandle, TextureOptions, Vec2,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::Instant;

const BG_JPG: &[u8] = include_bytes!("../assets/background.jpg");
const LOGO_PNG: &[u8] = include_bytes!("../assets/Riot_Manager_white.png");
const DEFAULT_JPG: &[u8] = include_bytes!("../assets/Default.jpg");

pub const WINDOW_SIZE: [f32; 2] = [800.0, 500.0];
const BG_COLOR: Color32 = Color32::from_rgb(0x01, 0x0A, 0x13);
const GOLD: Color32 = Color32::from_rgb(200, 170, 110);
const NAME_COLOR: Color32 = Color32::from_rgb(0xF0, 0xE6, 0xD2);
const PURPLE: Color32 = Color32::from_rgb(0x31, 0x16, 0x62);

/// Carousel key points by distance from the center: (distance, size, x offset, brightness)
const POINTS: [(f32, f32, f32, f32); 4] = [
    (0.0, 100.0, 0.0, 1.0),
    (1.0, 72.0, 130.0, 0.55),
    (2.0, 52.0, 225.0, 0.3),
    (3.0, 36.0, 300.0, 0.1),
];
const CAROUSEL_CENTER: Pos2 = Pos2::new(400.0, 238.0);
const ANIM_SECS: f32 = 0.28;

enum Msg {
    Icon { generation: u64, riot_id: String, image: ColorImage, rank: Option<RankData> },
    Failed { generation: u64, riot_id: String, reason: String },
    Status(String),
    LoginDone,
    /// the login thread waits for the answer: close Riot?
    AskClose { what: String, account: String, reply: std::sync::mpsc::Sender<bool> },
}

struct ClosePrompt {
    what: String,
    account: String,
    reply: std::sync::mpsc::Sender<bool>,
}

struct Item {
    profile: Profile,
    texture: Option<TextureHandle>,
    rank: Option<RankData>,
    error: Option<String>,
}

enum View {
    Main,
    Edit { original: Option<String>, riot_id: String, username: String, password: String, error: Option<String> },
    ConfirmDelete(String),
}

pub struct App {
    profiles: Vec<Profile>,
    items: Vec<Item>,
    generation: u64,
    // carousel animation
    pos: f32,
    target: i64,
    anim_from: f32,
    anim_start: Option<Instant>,
    scroll_acc: f32,
    // textures
    bg: TextureHandle,
    logo: TextureHandle,
    default_icon: TextureHandle,
    // state
    game: Game,
    status: String,
    view: View,
    login_running: Arc<AtomicBool>,
    close_prompt: Option<ClosePrompt>,
    /// portable mode, first start: number of this PC's accounts to offer
    copy_prompt: usize,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
}

fn decode(bytes: &[u8]) -> Option<ColorImage> {
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    Some(ColorImage::from_rgba_unmultiplied(size, img.as_raw()))
}

fn ease_out_cubic(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(3)
}

fn interp(dist: f32) -> (f32, f32, f32) {
    let dist = dist.min(POINTS[3].0);
    for w in POINTS.windows(2) {
        let (d0, s0, x0, b0) = w[0];
        let (d1, s1, x1, b1) = w[1];
        if dist <= d1 {
            let t = (dist - d0) / (d1 - d0);
            return (s0 + (s1 - s0) * t, x0 + (x1 - x0) * t, b0 + (b1 - b0) * t);
        }
    }
    (POINTS[3].1, POINTS[3].2, POINTS[3].3)
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let ctx = &cc.egui_ctx;
        let tex = |name: &str, bytes: &[u8]| {
            ctx.load_texture(name, decode(bytes).expect("embedded image"), TextureOptions::LINEAR)
        };
        let (tx, rx) = channel();
        let mut app = Self {
            profiles: Vec::new(),
            items: Vec::new(),
            generation: 0,
            pos: 0.0,
            target: 0,
            anim_from: 0.0,
            anim_start: None,
            scroll_acc: 0.0,
            bg: tex("background", BG_JPG),
            logo: tex("logo", LOGO_PNG),
            default_icon: tex("default", DEFAULT_JPG),
            game: Game::League,
            status: String::new(),
            view: View::Main,
            login_running: Arc::new(AtomicBool::new(false)),
            close_prompt: None,
            copy_prompt: storage::copyable_accounts(),
            tx,
            rx,
        };
        app.reload(ctx);
        app
    }

    // ---------- data ----------

    /// (Re)load profiles and start loading every icon/rank in the background.
    fn reload(&mut self, ctx: &Context) {
        self.generation += 1;
        self.profiles = storage::load_profiles();
        let cache = storage::load_cache();
        self.items = self
            .profiles
            .iter()
            .map(|p| Item { profile: p.clone(), texture: None, rank: None, error: None })
            .collect();

        for item in &mut self.items {
            let riot_id = item.profile.riot_id.clone();
            let cached = cache.get(&riot_id).cloned();
            if let Some(c) = &cached {
                item.rank = c.opgg_data.clone(); // show the old rank meanwhile
            }
            let (tx, ctx, generation) = (self.tx.clone(), ctx.clone(), self.generation);
            std::thread::spawn(move || {
                // fresh cache + icon on disk: no network needed
                let local = cached.filter(|c| c.is_fresh()).and_then(|c| {
                    let path = c.icon_path()?;
                    let bytes = std::fs::read(path).ok()?;
                    Some((decode(&bytes)?, c.opgg_data))
                });
                let msg = match local {
                    Some((image, rank)) => Msg::Icon { generation, riot_id, image, rank },
                    None => match opgg::fetch(&riot_id).and_then(|(entry, path)| {
                        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
                        let image = decode(&bytes).ok_or("icône illisible")?;
                        Ok((image, entry.opgg_data))
                    }) {
                        Ok((image, rank)) => Msg::Icon { generation, riot_id, image, rank },
                        Err(reason) => {
                            storage::log(&format!("OP.GG failed for {riot_id}: {reason}"));
                            Msg::Failed { generation, riot_id, reason }
                        }
                    },
                };
                let _ = tx.send(msg);
                ctx.request_repaint();
            });
        }

        let n = self.items.len() as i64;
        self.target = if n > 0 { self.target.rem_euclid(n) } else { 0 };
        self.pos = self.target as f32;
        self.anim_start = None;
    }

    fn handle_messages(&mut self, ctx: &Context) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Icon { generation, riot_id, image, rank } if generation == self.generation => {
                    if let Some(item) = self.items.iter_mut().find(|i| i.profile.riot_id == riot_id) {
                        item.texture = Some(ctx.load_texture(format!("icon-{riot_id}"), image, TextureOptions::LINEAR));
                        item.rank = rank;
                        item.error = None;
                    }
                }
                Msg::Failed { generation, riot_id, reason } if generation == self.generation => {
                    if let Some(item) = self.items.iter_mut().find(|i| i.profile.riot_id == riot_id) {
                        item.error = Some(reason);
                    }
                }
                Msg::Status(s) => self.status = s,
                Msg::LoginDone => self.close_prompt = None,
                Msg::AskClose { what, account, reply } => self.close_prompt = Some(ClosePrompt { what, account, reply }),
                _ => {} // stale message from before a reload
            }
        }
    }

    fn save_profiles(&mut self, ctx: &Context) {
        if let Err(e) = storage::save_profiles(&self.profiles) {
            self.status = format!("Erreur d'enregistrement : {e}");
        }
        self.reload(ctx);
    }

    // ---------- carousel ----------

    /// With 3+ accounts the carousel loops. With 2 it can't loop without one
    /// account jumping from one side to the other, so it is a plain strip.
    fn loops(&self) -> bool {
        self.items.len() >= 3
    }

    fn wrap(&self, d: f32) -> f32 {
        if !self.loops() {
            return d;
        }
        let n = self.items.len() as f32;
        (d + n / 2.0).rem_euclid(n) - n / 2.0
    }

    fn center_index(&self) -> Option<usize> {
        let n = self.items.len() as i64;
        (n > 0).then(|| self.target.rem_euclid(n) as usize)
    }

    fn go_to(&mut self, target: i64) {
        if self.items.is_empty() {
            return;
        }
        let target = if self.loops() { target } else { target.clamp(0, self.items.len() as i64 - 1) };
        if target == self.target && self.anim_start.is_none() {
            return;
        }
        self.anim_from = self.pos;
        self.anim_start = Some(Instant::now());
        self.target = target;
    }

    fn step(&mut self, delta: i64) {
        self.go_to(self.target + delta);
    }

    fn animate(&mut self, ctx: &Context) {
        if let Some(start) = self.anim_start {
            let t = start.elapsed().as_secs_f32() / ANIM_SECS;
            if t >= 1.0 {
                self.pos = self.target as f32;
                self.anim_start = None;
            } else {
                self.pos = self.anim_from + (self.target as f32 - self.anim_from) * ease_out_cubic(t);
                ctx.request_repaint();
            }
        }
    }

    fn launch(&mut self, index: usize, ctx: &Context) {
        if self.login_running.swap(true, Ordering::SeqCst) {
            self.status = "Une connexion est déjà en cours…".into();
            return;
        }
        let profile = self.items[index].profile.clone();
        let (game, tx, ctx, running) = (self.game, self.tx.clone(), ctx.clone(), self.login_running.clone());
        self.status = format!("{} : lancement…", opgg::clean_riot_id(&profile.riot_id));
        std::thread::spawn(move || {
            let send = |s: String| {
                let _ = tx.send(Msg::Status(s));
                ctx.request_repaint();
            };
            let account = opgg::clean_riot_id(&profile.riot_id);
            let confirm = |what: String| -> bool {
                let (reply, answer) = std::sync::mpsc::channel();
                let _ = tx.send(Msg::AskClose { what, account: account.clone(), reply });
                ctx.request_repaint();
                answer.recv().unwrap_or(false)
            };
            riot::launch_and_login(&profile.username, &profile.password, game, &send, &confirm);
            running.store(false, Ordering::SeqCst);
            let _ = tx.send(Msg::LoginDone);
        });
    }

    // ---------- drawing ----------

    fn draw_background(&self, painter: &egui::Painter, rect: Rect) {
        painter.rect_filled(rect, Rounding::ZERO, BG_COLOR);
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        painter.image(self.bg.id(), rect, uv, Color32::from_white_alpha(166));
        let logo = Rect::from_min_size(rect.min + Vec2::new(50.0, 50.0), Vec2::new(220.0, 100.0));
        painter.image(self.logo.id(), logo, uv, Color32::from_white_alpha(191));
    }

    fn arrow_button(&mut self, ui: &mut egui::Ui, rect: Rect, text: &str, id: &str) -> bool {
        let resp = ui.interact(rect, Id::new(id), Sense::click());
        let alpha = if resp.hovered() { 170 } else { 110 };
        let c = PURPLE;
        ui.painter().rect_filled(rect, Rounding::same(8.0), Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), alpha));
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, text, FontId::new(30.0, FontFamily::Name("bold".into())), Color32::from_white_alpha(220));
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        resp.clicked()
    }

    fn draw_carousel(&mut self, ui: &mut egui::Ui, origin: Pos2) {
        let center = origin + CAROUSEL_CENTER.to_vec2();
        if self.items.is_empty() {
            ui.painter().text(
                center,
                Align2::CENTER_CENTER,
                "Aucun compte — ajoute-en un avec +",
                FontId::new(16.0, FontFamily::Name("bold".into())),
                NAME_COLOR,
            );
            return;
        }

        let mut visible: Vec<(f32, f32, usize)> = (0..self.items.len())
            .map(|i| {
                let off = self.wrap(i as f32 - self.pos);
                (off.abs(), off, i)
            })
            .filter(|v| v.0 <= 2.95)
            .collect();
        // far ones first: the centered one is painted (and gets the hover) last
        visible.sort_by(|a, b| b.0.total_cmp(&a.0));

        let clip = Rect::from_min_size(origin + Vec2::new(100.0, 180.0), Vec2::new(600.0, 120.0));
        let painter = ui.painter().with_clip_rect(clip);
        let mut action: Option<(usize, bool)> = None; // (index, right-click menu?)
        let mut menu: Option<(usize, &'static str)> = None;

        for (dist, off, i) in visible {
            let (size, dx, mut bright) = interp(dist);
            let c = Pos2::new(center.x + dx * off.signum(), center.y);
            let rect = Rect::from_center_size(c, Vec2::splat(size));
            let resp = ui.interact(rect.intersect(clip), Id::new(("account", i)), Sense::click());
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                if dist > 0.5 {
                    bright = (bright + 0.25).min(1.0);
                }
            }
            let tex = self.items[i].texture.as_ref().unwrap_or(&self.default_icon);
            let g = (bright * 255.0) as u8;
            painter.image(tex.id(), rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::from_rgb(g, g, g));
            if dist < 0.5 {
                painter.rect_stroke(rect.expand(2.0), Rounding::same(2.0), Stroke::new(2.0_f32, GOLD));
            }
            if resp.clicked() {
                action = Some((i, false));
            }
            resp.context_menu(|ui| {
                if ui.button("Modifier").clicked() {
                    menu = Some((i, "edit"));
                    ui.close_menu();
                }
                if ui.button("Supprimer").clicked() {
                    menu = Some((i, "delete"));
                    ui.close_menu();
                }
            });
        }

        // name + rank of the centered account
        if let Some(ci) = self.center_index() {
            let item = &self.items[ci];
            let name = opgg::clean_riot_id(&item.profile.riot_id);
            ui.painter().text(center + Vec2::new(0.0, 68.0), Align2::CENTER_CENTER, name,
                FontId::new(16.0, FontFamily::Name("bold".into())), NAME_COLOR);
            let rank = match (&item.rank, &item.error) {
                (Some(r), _) => r.display(),
                (None, Some(e)) => format!("OP.GG : {e}"),
                (None, None) => "…".into(),
            };
            ui.painter().text(center + Vec2::new(0.0, 90.0), Align2::CENTER_CENTER, rank,
                FontId::new(13.0, FontFamily::Proportional), GOLD);
        }

        if let Some((i, _)) = action {
            let off = self.wrap(i as f32 - self.target as f32);
            if off.abs() < 0.5 {
                self.launch(i, ui.ctx());
            } else {
                self.go_to(self.target + off.round() as i64);
            }
        }
        if let Some((i, what)) = menu {
            let p = self.items[i].profile.clone();
            self.view = if what == "edit" {
                View::Edit { original: Some(p.riot_id.clone()), riot_id: p.riot_id, username: p.username, password: p.password, error: None }
            } else {
                View::ConfirmDelete(p.riot_id)
            };
        }
    }

    fn main_view(&mut self, ui: &mut egui::Ui) {
        let origin = ui.max_rect().min;
        let ctx = ui.ctx().clone();

        // keyboard + mouse wheel navigation
        let (left, right, enter, wheel) = ctx.input(|i| {
            (i.key_pressed(Key::ArrowLeft), i.key_pressed(Key::ArrowRight), i.key_pressed(Key::Enter), i.raw_scroll_delta.y)
        });
        if left {
            self.step(-1);
        }
        if right {
            self.step(1);
        }
        if enter {
            if let Some(ci) = self.center_index() {
                self.launch(ci, &ctx);
            }
        }
        self.scroll_acc += wheel;
        while self.scroll_acc >= 40.0 {
            self.step(-1);
            self.scroll_acc -= 40.0;
        }
        while self.scroll_acc <= -40.0 {
            self.step(1);
            self.scroll_acc += 40.0;
        }

        self.draw_carousel(ui, origin);

        let prev = Rect::from_min_size(origin + Vec2::new(55.0, 183.0), Vec2::new(40.0, 110.0));
        let next = Rect::from_min_size(origin + Vec2::new(705.0, 183.0), Vec2::new(40.0, 110.0));
        if self.arrow_button(ui, prev, "‹", "prev") {
            self.step(-1);
        }
        if self.arrow_button(ui, next, "›", "next") {
            self.step(1);
        }

        // add account
        let add = Rect::from_center_size(origin + Vec2::new(400.0, 400.0), Vec2::splat(56.0));
        let resp = ui.interact(add, Id::new("add"), Sense::click());
        let alpha = if resp.hovered() { 200 } else { 130 };
        ui.painter().rect_filled(add, Rounding::same(28.0), Color32::from_rgba_unmultiplied(PURPLE.r(), PURPLE.g(), PURPLE.b(), alpha));
        ui.painter().rect_stroke(add, Rounding::same(28.0), Stroke::new(1.5_f32, GOLD.gamma_multiply(0.7)));
        ui.painter().text(add.center() - Vec2::new(0.0, 2.0), Align2::CENTER_CENTER, "+", FontId::new(34.0, FontFamily::Proportional), NAME_COLOR);
        if resp.hovered() {
            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if resp.on_hover_text("Ajouter un compte").clicked() {
            self.view = View::Edit { original: None, riot_id: String::new(), username: String::new(), password: String::new(), error: None };
        }

        // game selection
        let combo_rect = Rect::from_min_size(origin + Vec2::new(615.0, 455.0), Vec2::new(170.0, 28.0));
        ui.put(combo_rect, |ui: &mut egui::Ui| {
            egui::ComboBox::from_id_salt("game")
                .width(160.0)
                .selected_text(self.game.label())
                .show_ui(ui, |ui| {
                    for g in Game::ALL {
                        ui.selectable_value(&mut self.game, g, g.label());
                    }
                })
                .response
        });

        // status line
        if !self.status.is_empty() {
            ui.painter().text(origin + Vec2::new(16.0, 469.0), Align2::LEFT_CENTER, &self.status,
                FontId::new(12.0, FontFamily::Proportional), Color32::from_gray(190));
        }
    }

    fn edit_view(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let View::Edit { original, riot_id, username, password, error } = &mut self.view else { return };
        let mut done: Option<bool> = None; // Some(true) = save, Some(false) = cancel

        let panel = Rect::from_center_size(ui.max_rect().center(), Vec2::new(340.0, 330.0));
        ui.painter().rect_filled(panel, Rounding::same(10.0), Color32::from_rgba_unmultiplied(1, 10, 19, 225));
        ui.painter().rect_stroke(panel, Rounding::same(10.0), Stroke::new(1.0_f32, GOLD.gamma_multiply(0.5)));

        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(panel.shrink(20.0)), |ui| {
            ui.vertical(|ui| {
                let title = if original.is_some() { "Modifier le compte" } else { "Nouveau compte" };
                ui.label(egui::RichText::new(title).font(FontId::new(18.0, FontFamily::Name("bold".into()))).color(NAME_COLOR));
                ui.add_space(10.0);
                let field = |ui: &mut egui::Ui, label: &str, value: &mut String, secret: bool, hint: &str| {
                    ui.label(egui::RichText::new(label).strong().color(GOLD));
                    ui.add(egui::TextEdit::singleline(value).password(secret).hint_text(hint).desired_width(300.0).margin(Vec2::new(8.0, 6.0)))
                };
                let first = field(ui, "Riot ID", riot_id, false, "Pseudo#TAG");
                if ui.ctx().memory(|m| m.focused().is_none()) {
                    first.request_focus();
                }
                ui.add_space(6.0);
                field(ui, "Nom d'utilisateur", username, false, "identifiant de connexion Riot");
                ui.add_space(6.0);
                field(ui, "Mot de passe", password, true, "");
                ui.add_space(10.0);
                if let Some(e) = error.as_ref() {
                    ui.colored_label(Color32::from_rgb(240, 110, 100), e);
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.add(egui::Button::new("Annuler").min_size(Vec2::new(140.0, 32.0))).clicked() {
                        done = Some(false);
                    }
                    let save = egui::Button::new(egui::RichText::new("Enregistrer").strong()).fill(PURPLE).min_size(Vec2::new(150.0, 32.0));
                    if ui.add(save).clicked() {
                        done = Some(true);
                    }
                });
            });
        });

        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            done = Some(false);
        }
        if ctx.input(|i| i.key_pressed(Key::Enter)) {
            done = Some(true);
        }

        match done {
            Some(false) => self.view = View::Main,
            Some(true) => {
                let new = Profile {
                    riot_id: opgg::clean_riot_id(riot_id),
                    username: username.trim().to_string(),
                    password: password.clone(),
                };
                if new.riot_id.is_empty() || new.username.is_empty() || new.password.is_empty() {
                    *error = Some("Tous les champs doivent être remplis".into());
                    return;
                }
                if !new.riot_id.contains('#') {
                    *error = Some("Le Riot ID doit contenir le #tag (ex : Pseudo#EUW)".into());
                    return;
                }
                let original = original.clone();
                let duplicate = self.profiles.iter().any(|p| p.riot_id == new.riot_id && Some(&p.riot_id) != original.as_ref());
                if duplicate {
                    if let View::Edit { error, .. } = &mut self.view {
                        *error = Some("Ce Riot ID est déjà enregistré".into());
                    }
                    return;
                }
                match &original {
                    Some(old) => {
                        if let Some(p) = self.profiles.iter_mut().find(|p| &p.riot_id == old) {
                            *p = new;
                        }
                    }
                    None => {
                        self.profiles.push(new);
                        self.target = self.profiles.len() as i64 - 1; // show the new one
                    }
                }
                self.view = View::Main;
                self.save_profiles(&ctx);
            }
            None => {}
        }
    }

    fn close_view(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let Some(prompt) = &self.close_prompt else { return };
        let panel = Rect::from_center_size(ui.max_rect().center(), Vec2::new(420.0, 170.0));
        ui.painter().rect_filled(panel, Rounding::same(10.0), Color32::from_rgba_unmultiplied(1, 10, 19, 235));
        ui.painter().rect_stroke(panel, Rounding::same(10.0), Stroke::new(1.0_f32, GOLD.gamma_multiply(0.5)));
        let mut choice = None;
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(panel.shrink(20.0)), |ui| {
            ui.vertical_centered(|ui| {
                ui.label(egui::RichText::new(&prompt.what)
                    .font(FontId::new(17.0, FontFamily::Name("bold".into()))).color(NAME_COLOR));
                ui.label(format!("Fermer Riot pour se connecter avec {} ?", prompt.account));
                ui.label(egui::RichText::new("Une partie en cours sera quittée.").small().color(Color32::from_gray(160)));
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    ui.add_space(50.0);
                    if ui.add(egui::Button::new("Annuler").min_size(Vec2::new(120.0, 30.0))).clicked() {
                        choice = Some(false);
                    }
                    let close = egui::Button::new(egui::RichText::new("Fermer et connecter").strong())
                        .fill(Color32::from_rgb(150, 40, 40)).min_size(Vec2::new(150.0, 30.0));
                    if ui.add(close).clicked() {
                        choice = Some(true);
                    }
                });
            });
        });
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            choice = Some(false);
        }
        if let Some(yes) = choice {
            if let Some(p) = self.close_prompt.take() {
                let _ = p.reply.send(yes);
            }
        }
    }

    /// First start from a USB stick: bring this PC's accounts along?
    fn copy_view(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let n = self.copy_prompt;
        let panel = Rect::from_center_size(ui.max_rect().center(), Vec2::new(440.0, 145.0));
        ui.painter().rect_filled(panel, Rounding::same(10.0), Color32::from_rgba_unmultiplied(1, 10, 19, 235));
        ui.painter().rect_stroke(panel, Rounding::same(10.0), Stroke::new(1.0_f32, GOLD.gamma_multiply(0.5)));
        let mut choice = None;
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(panel.shrink(20.0)), |ui| {
            ui.vertical_centered(|ui| {
                ui.label(egui::RichText::new("Première utilisation sur cette clé")
                    .font(FontId::new(17.0, FontFamily::Name("bold".into()))).color(NAME_COLOR));
                ui.label(if n == 1 {
                    "Copier le compte de ce PC sur la clé ?".to_string()
                } else {
                    format!("Copier les {n} comptes de ce PC sur la clé ?")
                });
                ui.label(egui::RichText::new("Les mots de passe seront lisibles par toute personne qui a la clé.")
                    .small().color(Color32::from_gray(160)));
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    ui.add_space(60.0);
                    if ui.add(egui::Button::new("Non").min_size(Vec2::new(120.0, 30.0))).clicked() {
                        choice = Some(false);
                    }
                    let copy = egui::Button::new(egui::RichText::new("Copier").strong())
                        .fill(PURPLE).min_size(Vec2::new(140.0, 30.0));
                    if ui.add(copy).clicked() {
                        choice = Some(true);
                    }
                });
            });
        });
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            choice = Some(false);
        }
        let Some(copy) = choice else { return };
        self.copy_prompt = 0;
        // "Non" writes an empty list, so the question isn't asked again
        let result = if copy { storage::copy_accounts_from_pc() } else { storage::save_profiles(&[]) };
        self.status = match result {
            Ok(()) if copy => "Comptes copiés sur la clé".into(),
            Ok(()) => String::new(),
            Err(e) => format!("Écriture impossible sur la clé : {e}"),
        };
        self.reload(&ctx);
    }

    fn delete_view(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let View::ConfirmDelete(riot_id) = &self.view else { return };
        let riot_id = riot_id.clone();
        let panel = Rect::from_center_size(ui.max_rect().center(), Vec2::new(380.0, 150.0));
        ui.painter().rect_filled(panel, Rounding::same(10.0), Color32::from_rgba_unmultiplied(1, 10, 19, 230));
        ui.painter().rect_stroke(panel, Rounding::same(10.0), Stroke::new(1.0_f32, GOLD.gamma_multiply(0.5)));
        let mut choice = None;
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(panel.shrink(20.0)), |ui| {
            ui.vertical_centered(|ui| {
                ui.label(egui::RichText::new(format!("Supprimer {} ?", opgg::clean_riot_id(&riot_id)))
                    .font(FontId::new(17.0, FontFamily::Name("bold".into()))).color(NAME_COLOR));
                ui.label("Le compte sera retiré de la liste.");
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    ui.add_space(40.0);
                    if ui.add(egui::Button::new("Annuler").min_size(Vec2::new(120.0, 30.0))).clicked() {
                        choice = Some(false);
                    }
                    let del = egui::Button::new(egui::RichText::new("Supprimer").strong())
                        .fill(Color32::from_rgb(150, 40, 40)).min_size(Vec2::new(120.0, 30.0));
                    if ui.add(del).clicked() {
                        choice = Some(true);
                    }
                });
            });
        });
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            choice = Some(false);
        }
        match choice {
            Some(true) => {
                self.profiles.retain(|p| p.riot_id != riot_id);
                self.view = View::Main;
                self.save_profiles(&ctx);
            }
            Some(false) => self.view = View::Main,
            None => {}
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        self.handle_messages(ctx);
        self.animate(ctx);

        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(BG_COLOR))
            .show(ctx, |ui| {
                let rect = ui.max_rect();
                self.draw_background(ui.painter(), rect);
                if self.close_prompt.is_some() {
                    self.close_view(ui);
                    return;
                }
                if self.copy_prompt > 0 {
                    self.copy_view(ui);
                    return;
                }
                match self.view {
                    View::Main => self.main_view(ui),
                    View::Edit { .. } => self.edit_view(ui),
                    View::ConfirmDelete(_) => self.delete_view(ui),
                }
            });
    }
}
