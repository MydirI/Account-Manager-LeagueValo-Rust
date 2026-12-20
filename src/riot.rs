//! Launch the Riot Client and type the account credentials into it.

use crate::{detect, storage, win};
use std::path::PathBuf;
use std::process::Command;
use std::thread::sleep;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Game {
    League,
    Valorant,
}

impl Game {
    pub const ALL: [Game; 2] = [Game::League, Game::Valorant];

    pub fn label(self) -> &'static str {
        match self {
            Game::League => "League of Legends",
            Game::Valorant => "Valorant",
        }
    }
    fn product(self) -> &'static str {
        match self {
            Game::League => "league_of_legends",
            Game::Valorant => "valorant",
        }
    }
    fn client_process(self) -> &'static str {
        match self {
            Game::League => "LeagueClientUx.exe",
            Game::Valorant => "VALORANT.exe",
        }
    }
}

const RIOT_WINDOW: &str = "Riot Client";
const RIOT_SERVICES: &str = "RiotClientServices.exe";

/// Where the Riot Client is installed: Riot's own install registry file,
/// falling back to the default location.
fn riot_client_path() -> Option<PathBuf> {
    let installs = PathBuf::from(r"C:\ProgramData\Riot Games\RiotClientInstalls.json");
    if let Ok(text) = std::fs::read_to_string(installs) {
        if let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) {
            for key in ["rc_default", "rc_live", "rc_beta"] {
                if let Some(p) = json.get(key).and_then(|v| v.as_str()) {
                    let p = PathBuf::from(p);
                    if p.exists() {
                        return Some(p);
                    }
                }
            }
        }
    }
    let default = PathBuf::from(r"C:\Riot Games\Riot Client\RiotClientServices.exe");
    default.exists().then_some(default)
}

/// Riot Client, League and Valorant processes (not Vanguard, which is a
/// protected system service and doesn't need restarting).
const RIOT_PROCESSES: &[&str] = &[
    "RiotClientServices.exe",
    "Riot Client.exe",
    "RiotClientUx.exe",
    "RiotClientUxRender.exe",
    "RiotClientCrashHandler.exe",
    "LeagueClient.exe",
    "LeagueClientUx.exe",
    "LeagueClientUxRender.exe",
    "League of Legends.exe",
    "LeagueCrashHandler64.exe",
    "VALORANT.exe",
    "VALORANT-Win64-Shipping.exe",
];

fn riot_running() -> bool {
    RIOT_PROCESSES.iter().any(|p| win::process_running(p))
}

/// Close everything Riot so the client / game can be started cleanly again.
/// Returns false if some process could not be closed.
fn kill_all() -> bool {
    let mut killed = 0;
    for _ in 0..20 {
        let (k, f) = win::kill_processes(RIOT_PROCESSES);
        killed += k;
        if k == 0 && f == 0 {
            break;
        }
        sleep(Duration::from_millis(250));
    }
    storage::log(&format!("closed {killed} Riot processes"));
    !riot_running()
}

/// Forget the Riot Client's "stay signed in" session, otherwise the restarted
/// client signs the previous account in by itself instead of showing the
/// login form. Kept as .old next to it.
fn forget_riot_session() {
    let Some(local) = std::env::var_os("LOCALAPPDATA") else { return };
    let file = PathBuf::from(local).join(r"Riot Games\Riot Client\Data\RiotGamesPrivateSettings.yaml");
    if file.exists() {
        let _ = std::fs::rename(&file, file.with_extension("yaml.old"));
    }
}

/// Is the Riot Client open on its login form right now?
fn login_form_visible() -> bool {
    let Some(h) = win::find_window(RIOT_WINDOW) else { return false };
    let Some(shot) = win::capture_window_gray(h) else { return false };
    detect::locate(&shot, load_hint(), true).click.is_some()
}

fn wait_until(timeout: Duration, f: impl FnMut() -> bool) -> bool {
    wait_every(timeout, Duration::from_millis(200), f)
}

fn wait_every(timeout: Duration, interval: Duration, mut f: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if f() {
            return true;
        }
        sleep(interval);
    }
    false
}

/// Full flow; `status` receives short French messages for the UI.
/// `confirm` asks the user (with a short description of what is open) before
/// anything Riot gets closed; false = leave everything as it is.
pub fn launch_and_login(
    username: &str,
    password: &str,
    game: Game,
    status: &dyn Fn(String),
    confirm: &dyn Fn(String) -> bool,
) {
    let say = |m: &str| {
        storage::log(m);
        status(m.to_string());
    };

    // Reuse the client only if it is waiting on its login form; otherwise
    // (game open, client stuck, another account signed in) start from scratch.
    let ready = win::process_running(RIOT_SERVICES)
        && !win::process_running(Game::League.client_process())
        && !win::process_running(Game::Valorant.client_process())
        && login_form_visible();
    if !ready && riot_running() {
        let open = Game::ALL
            .into_iter()
            .find(|g| win::process_running(g.client_process()))
            .map(|g| format!("{} est ouvert", g.label()))
            .unwrap_or_else(|| "Le Riot Client est ouvert".to_string());
        if !confirm(open) {
            say("Connexion annulée — Riot laissé ouvert");
            return;
        }
        say("Fermeture de Riot…");
        if !kill_all() {
            say("Impossible de fermer Riot (lance l'appli en administrateur ?)");
            return;
        }
        forget_riot_session();
        sleep(Duration::from_millis(500));
    }

    if !win::process_running(RIOT_SERVICES) {
        let Some(path) = riot_client_path() else {
            say("Riot Client introuvable (installé ailleurs que C:\\Riot Games ?)");
            return;
        };
        say("Lancement du Riot Client…");
        if let Err(e) = Command::new(&path)
            .arg(format!("--launch-product={}", game.product()))
            .arg("--launch-patchline=live")
            .spawn()
        {
            say(&format!("Impossible de lancer le Riot Client : {e}"));
            return;
        }
        if !wait_until(Duration::from_secs(30), || win::process_running(RIOT_SERVICES)) {
            say("Le Riot Client ne démarre pas");
            return;
        }
    }

    say("Recherche de la fenêtre de connexion…");
    // The Riot Client can replace its window while starting (loading screen,
    // update...), so the window is looked up again on every attempt.
    let mut hint = load_hint();
    let mut best = 0.0f32;
    let mut target = None;
    let mut hwnd = None;
    let mut activated = None;
    let started = Instant::now();
    // a full (~1 s) search only every 2 s; in between, check the remembered
    // position every 100 ms so the form is caught as soon as it appears
    let mut last_full: Option<Instant> = None;
    let found = wait_every(Duration::from_secs(90), Duration::from_millis(100), || {
        if win::process_running(game.client_process()) {
            return true; // already signed in: the game started by itself
        }
        let Some(h) = win::find_window(RIOT_WINDOW) else { return false };
        if hwnd.is_none() {
            storage::log(&format!("Riot Client window after {} ms", started.elapsed().as_millis()));
        }
        hwnd = Some(h);
        if activated != Some(h) {
            // bring it forward early so it has settled by the time the form is found
            win::activate(h);
            activated = Some(h);
        }
        // capture the window itself: works even if a game or this app covers it
        let Some((l, t, _, _)) = win::window_rect(h) else { return false };
        let Some(shot) = win::capture_window_gray(h) else { return false };
        let full = hint.is_none() || last_full.map_or(true, |t| t.elapsed() >= Duration::from_secs(2));
        if full {
            last_full = Some(Instant::now());
        }
        let f = detect::locate(&shot, hint, full);
        best = best.max(f.score);
        if let Some((x, y)) = f.click {
            target = Some((l + x, t + y));
            if f.hint != hint {
                hint = f.hint;
                save_hint(hint);
            }
            return true;
        }
        false
    });
    let Some((x, y)) = target else {
        if found {
            say(&format!("{} lancé (déjà connecté)", game.label()));
        } else {
            say(&format!("Champ de connexion introuvable (score {best:.2}, seuil {})", detect::MATCH_THRESHOLD));
        }
        return;
    };
    let hwnd = hwnd.expect("set together with target");
    storage::log(&format!("login field found, score {best:.2}, {} ms", started.elapsed().as_millis()));

    say("Connexion…");
    // Never type anywhere else than the Riot Client (a game, a chat...).
    if !win::activate(hwnd) {
        say("Le Riot Client ne passe pas au premier plan (jeu en plein écran ?) — rien n'a été tapé");
        return;
    }
    win::click(x, y);
    sleep(Duration::from_millis(60));

    // Characters are typed directly (no clipboard), only while the Riot
    // Client is the foreground window.
    let fill = |text: &str| -> bool {
        if !win::is_foreground(hwnd) {
            return false;
        }
        win::ctrl(win::VK_A); // replace whatever is already in the field
        win::type_text(text);
        win::is_foreground(hwnd)
    };
    let mut sent = fill(username);
    if sent {
        win::key_tap(win::VK_TAB);
        sleep(Duration::from_millis(30));
        sent = fill(password);
    }
    if sent && win::is_foreground(hwnd) {
        win::key_tap(win::VK_RETURN);
        storage::log(&format!("credentials sent {} ms after start", started.elapsed().as_millis()));
        say(&format!("Identifiants envoyés — lancement de {}", game.label()));
    } else {
        say("Le Riot Client a perdu le premier plan pendant la saisie — connexion annulée");
    }
}

// ---------- remembered position of the login form ----------

fn hint_path() -> std::path::PathBuf {
    storage::data_dir().join("login_hint.json")
}

fn load_hint() -> Option<detect::Hint> {
    serde_json::from_str(&std::fs::read_to_string(hint_path()).ok()?).ok()
}

fn save_hint(hint: Option<detect::Hint>) {
    if let Some(h) = hint {
        if let Ok(json) = serde_json::to_string(&h) {
            let _ = std::fs::create_dir_all(storage::data_dir());
            let _ = std::fs::write(hint_path(), json);
        }
    }
}

#[cfg(test)]
mod live {
    /// Capture + detection on the real Riot Client window. Reads the screen only,
    /// never clicks or types. Run: cargo test --release live -- --ignored --nocapture
    #[test]
    #[ignore]
    fn detect_on_live_riot_client() {
        let hwnd = crate::win::find_window(super::RIOT_WINDOW).expect("Riot Client window");
        let shot = crate::win::capture_window_gray(hwnd).expect("capture");
        if let Ok(p) = std::env::var("SAVE_CAPTURE") {
            shot.save(p).unwrap();
        }
        let t = std::time::Instant::now();
        let f = crate::detect::locate(&shot, None, true);
        println!("window {:?} capture {:?} score {:.3} hit {:?} in {:?}", crate::win::window_rect(hwnd), shot.dimensions(), f.score, f.click, t.elapsed());
        assert!(f.click.is_some());
        // one polling step as done during login: capture + check remembered position
        let t = std::time::Instant::now();
        let shot = crate::win::capture_window_gray(hwnd).expect("capture");
        let t_cap = t.elapsed();
        let fast = crate::detect::locate(&shot, f.hint, false);
        println!("poll step: capture {:?} + check {:?} -> hit {:?}", t_cap, t.elapsed() - t_cap, fast.click);
        assert_eq!(fast.click, f.click);
    }
}
