//! Cliente TCP con interfaz de terminal a pantalla completa (TUI).
//!
//! Sin dependencias: el modo crudo se activa con `stty`, los colores y el
//! posicionamiento del cursor son secuencias ANSI escritas a mano. El render es
//! de fotograma completo (se redibuja toda la pantalla en cada cambio), centrado
//! como una mesa de juego, y la interacción es por teclado: flechas para elegir
//! carta, ↵ para jugar, `u` para cantar UNO, `k` para pillar, etc.
//!
//! Si la entrada estándar no es un terminal (p. ej. una tubería), se usa un modo
//! de respaldo basado en líneas para no romper la automatización.

use std::collections::VecDeque;
use std::io::{Read as _, Write as _};
use std::net::TcpStream;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;

use crate::audio::{self, Audio};
use crate::protocol::{encode, CardView, ClientMsg, PlayerView, ServerMsg, StateView};

// ---------- Códigos ANSI ----------
const RESET: &str = "\x1b[0m";
const BOLD: &str = "\x1b[1m";
const DIM: &str = "\x1b[2m";
const WHITE: &str = "\x1b[97m";
const GREY: &str = "\x1b[38;5;245m";
const GREEN: &str = "\x1b[38;5;46m";
const RED: &str = "\x1b[38;5;203m";
const YELLOW: &str = "\x1b[38;5;227m";
const CYAN: &str = "\x1b[38;5;51m";

const ALT_ENTER: &str = "\x1b[?1049h\x1b[?25l";
const ALT_LEAVE: &str = "\x1b[?25h\x1b[?1049l";

const CARD_W: usize = 5; // ancho interior de una carta
const CARD_OUT: usize = 7; // ancho total (borde + interior + borde)
const CARD_STEP: usize = 8; // carta + separación

// ---------- Estado de la interfaz ----------

#[derive(PartialEq)]
enum Mode {
    Normal,
    Chat,
    Help,
    Wild(usize),
}

struct Ui {
    state: Option<StateView>,
    lobby: Vec<String>,
    seats: usize,
    started: bool,
    seat: usize,
    me: String,
    log: VecDeque<String>,
    chat: VecDeque<String>,
    sel: usize,
    mode: Mode,
    input: String,
    status: String,
    winner: Option<String>,
    width: usize,
    prev_turn: bool,
    audio: Audio,
}

impl Ui {
    fn new(name: String, audio: Audio) -> Ui {
        Ui {
            state: None,
            lobby: Vec::new(),
            seats: 0,
            started: false,
            seat: 0,
            me: name,
            log: VecDeque::new(),
            chat: VecDeque::new(),
            sel: 0,
            mode: Mode::Normal,
            input: String::new(),
            status: String::new(),
            winner: None,
            width: term_width(),
            prev_turn: false,
            audio,
        }
    }

    fn push_log(&mut self, line: String) {
        if line.contains('💬') {
            self.chat.push_back(line);
            while self.chat.len() > 5 {
                self.chat.pop_front();
            }
        } else {
            self.log.push_back(line);
            while self.log.len() > 6 {
                self.log.pop_front();
            }
        }
    }
}

// ---------- Punto de entrada ----------

pub fn run(
    host: &str,
    port: u16,
    name: Option<String>,
    auto_start: bool,
    audio_on: bool,
) -> std::io::Result<()> {
    let addr = format!("{}:{}", host, port);
    let stream = TcpStream::connect(&addr)?;

    let mut writer = stream.try_clone()?;
    let reader = stream;

    let player_name = name.unwrap_or_else(|| "Jugador".to_string());
    writer.write_all(encode(&ClientMsg::Join { name: player_name.clone() }).as_bytes())?;
    if auto_start {
        writer.write_all(encode(&ClientMsg::Start).as_bytes())?;
    }

    let raw = RawGuard::enable();
    if raw.is_none() {
        return fallback_run(reader);
    }

    let audio = Audio::new(audio_on);
    audio.play_bgm("bgm_lobby.wav", true);
    let ui = Arc::new(Mutex::new(Ui::new(player_name, audio)));

    {
        let mut out = std::io::stdout();
        let _ = out.write_all(ALT_ENTER.as_bytes());
        let _ = out.flush();
    }

    {
        let ui = Arc::clone(&ui);
        thread::spawn(move || network_thread(reader, ui));
    }

    redraw(&ui.lock().unwrap());

    let mut stdin = std::io::stdin();
    let mut buf = [0u8; 32];
    loop {
        let n = match stdin.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(_) => break,
        };
        if !handle_input(&buf[..n], &mut writer, &ui) {
            break;
        }
    }

    ui.lock().unwrap().audio.stop_bgm();
    drop(raw);
    Ok(())
}

// ---------- Entrada de teclado ----------

enum Key {
    Char(char),
    Enter,
    Left,
    Right,
    Backspace,
    Esc,
    Quit,
    Unknown,
}

fn parse_key(b: &[u8]) -> Key {
    match b {
        [3] | [4] => Key::Quit,
        [13] | [10] => Key::Enter,
        [127] | [8] => Key::Backspace,
        [27] => Key::Esc,
        [27, b'[', b'C'] | [27, b'O', b'C'] => Key::Right,
        [27, b'[', b'D'] | [27, b'O', b'D'] => Key::Left,
        [27, b'[', b'A'] | [27, b'O', b'A'] => Key::Left,
        [27, b'[', b'B'] | [27, b'O', b'B'] => Key::Right,
        _ => {
            let s = String::from_utf8_lossy(b);
            match s.chars().next() {
                Some(c) if !c.is_control() => Key::Char(c),
                _ => Key::Unknown,
            }
        }
    }
}

fn handle_input(bytes: &[u8], writer: &mut TcpStream, ui: &Arc<Mutex<Ui>>) -> bool {
    let mut ui = ui.lock().unwrap();

    if ui.mode == Mode::Chat {
        match parse_key(bytes) {
            Key::Quit => return false,
            Key::Enter => {
                let msg = ui.input.trim().to_string();
                ui.input.clear();
                ui.mode = Mode::Normal;
                if !msg.is_empty() {
                    send(writer, &ClientMsg::Chat { msg });
                }
            }
            Key::Esc => {
                ui.input.clear();
                ui.mode = Mode::Normal;
            }
            Key::Backspace => {
                ui.input.pop();
            }
            Key::Char(c) => {
                if ui.input.chars().count() < 80 {
                    ui.input.push(c);
                }
            }
            _ => {}
        }
        redraw(&ui);
        return true;
    }

    if ui.mode == Mode::Help {
        if let Key::Quit = parse_key(bytes) {
            return false;
        }
        ui.mode = Mode::Normal;
        redraw(&ui);
        return true;
    }

    if let Mode::Wild(idx) = ui.mode {
        match parse_key(bytes) {
            Key::Quit => return false,
            Key::Esc => {
                ui.mode = Mode::Normal;
                ui.status = String::new();
            }
            Key::Char(c) => {
                if let Some(tag) = color_tag(c) {
                    ui.mode = Mode::Normal;
                    ui.status = String::new();
                    send(writer, &ClientMsg::Play { card: idx, color: Some(tag.to_string()) });
                }
            }
            _ => {}
        }
        redraw(&ui);
        return true;
    }

    // Modo normal.
    match parse_key(bytes) {
        Key::Quit => return false,
        Key::Char('q') | Key::Char('Q') => return false,
        Key::Char('?') | Key::Char('h') => ui.mode = Mode::Help,
        Key::Char('c') => {
            ui.mode = Mode::Chat;
            ui.input.clear();
        }
        Key::Char('u') | Key::Char('U') => {
            send(writer, &ClientMsg::Uno);
        }
        Key::Char('k') | Key::Char('K') => {
            send(writer, &ClientMsg::Catch);
        }
        Key::Char('m') | Key::Char('M') => {
            let on = ui.audio.toggle();
            if on {
                // Reanuda la música acorde al contexto.
                if ui.started && ui.winner.is_none() {
                    ui.audio.play_bgm("bgm_game.wav", true);
                } else if !ui.started {
                    ui.audio.play_bgm("bgm_lobby.wav", true);
                }
            }
            ui.status = format!("{}🔊 Sonido {}{}", DIM, if on { "activado" } else { "silenciado" }, RESET);
        }
        Key::Char('s') | Key::Char('S') if !ui.started => {
            send(writer, &ClientMsg::Start);
            ui.status = "Empezando…".to_string();
        }
        Key::Left => move_sel(&mut ui, -1),
        Key::Right => move_sel(&mut ui, 1),
        Key::Char(d @ '1'..='9') => {
            let n = (d as u8 - b'1') as usize;
            let len = ui.state.as_ref().map(|s| s.your_hand.len()).unwrap_or(0);
            if n < len {
                ui.sel = n;
                ui.audio.sfx("sfx_select.wav");
            }
        }
        Key::Char('d') | Key::Char('D') => {
            if turn_check(&mut ui) {
                send(writer, &ClientMsg::Draw);
            }
        }
        Key::Char('p') | Key::Char('P') => send(writer, &ClientMsg::Pass),
        Key::Enter | Key::Char(' ') => play_selected(&mut ui, writer),
        _ => {}
    }
    redraw(&ui);
    true
}

fn color_tag(c: char) -> Option<&'static str> {
    match c.to_ascii_lowercase() {
        'r' => Some("red"),
        'y' | 'a' => Some("yellow"),
        'g' | 'v' => Some("green"),
        'b' | 'z' => Some("blue"),
        _ => None,
    }
}

fn move_sel(ui: &mut Ui, delta: i64) {
    let len = ui.state.as_ref().map(|s| s.your_hand.len()).unwrap_or(0);
    if len == 0 {
        return;
    }
    ui.sel = (ui.sel as i64 + delta).rem_euclid(len as i64) as usize;
    ui.audio.sfx("sfx_select.wav");
}

fn turn_check(ui: &mut Ui) -> bool {
    match ui.state.as_ref() {
        Some(s) if s.your_turn => true,
        _ => {
            ui.audio.sfx("sfx_error.wav");
            ui.status = format!("{}No es tu turno.{}", DIM, RESET);
            false
        }
    }
}

fn play_selected(ui: &mut Ui, writer: &mut TcpStream) {
    let (is_wild, playable, your_turn) = match ui.state.as_ref() {
        Some(s) => (
            s.your_hand.get(ui.sel).map(|c| c.color.is_none()).unwrap_or(false),
            s.playable.contains(&ui.sel),
            s.your_turn,
        ),
        None => return,
    };
    if !your_turn {
        ui.audio.sfx("sfx_error.wav");
        ui.status = format!("{}No es tu turno.{}", DIM, RESET);
        return;
    }
    if !playable {
        ui.audio.sfx("sfx_error.wav");
        ui.status = format!("{}Esa carta no se puede jugar ahora.{}", DIM, RESET);
        return;
    }
    if is_wild {
        ui.status = format!("{}Comodín: elige color → R / Y / G / B{}", BOLD, RESET);
        ui.mode = Mode::Wild(ui.sel);
        return;
    }
    send(writer, &ClientMsg::Play { card: ui.sel, color: None });
}

fn send(writer: &mut TcpStream, msg: &ClientMsg) {
    let _ = writer.write_all(encode(msg).as_bytes());
}

// ---------- Hilo de red ----------

fn network_thread(reader: TcpStream, ui: Arc<Mutex<Ui>>) {
    use std::io::{BufRead as _, BufReader};
    let reader = BufReader::new(reader);
    for line in reader.lines() {
        let line = match line {
            Ok(l) => l,
            Err(_) => break,
        };
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let msg: ServerMsg = match serde_json::from_str(line) {
            Ok(m) => m,
            Err(_) => continue,
        };
        let mut ui = ui.lock().unwrap();
        match msg {
            ServerMsg::Welcome { seat, name } => {
                ui.seat = seat;
                ui.me = name;
            }
            ServerMsg::Lobby { players, seats, started } => {
                ui.lobby = players;
                ui.seats = seats;
                ui.started = started;
                if !started {
                    ui.audio.play_bgm("bgm_lobby.wav", true);
                }
            }
            ServerMsg::Log { lines } => {
                if let Some(sfx) = audio::sfx_for_log(&lines) {
                    ui.audio.sfx(sfx);
                }
                for l in lines {
                    ui.push_log(l);
                }
            }
            ServerMsg::Info { msg } => ui.status = format!("{}{}{}", CYAN, msg, RESET),
            ServerMsg::Error { msg } => {
                ui.audio.sfx("sfx_error.wav");
                ui.status = format!("{}✗ {}{}", RED, msg, RESET);
            }
            ServerMsg::GameOver { winner } => {
                ui.audio.stop_bgm();
                ui.audio.sfx("bgm_win.wav");
                ui.winner = Some(winner);
            }
            ServerMsg::State { view } => {
                ui.started = true;
                ui.audio.play_bgm("bgm_game.wav", true);
                apply_state(&mut ui, view);
            }
        }
        redraw(&ui);
    }
    let mut ui = ui.lock().unwrap();
    ui.status = format!("{}🔌 Conexión cerrada por el servidor. Pulsa q.{}", RED, RESET);
    redraw(&ui);
}

fn apply_state(ui: &mut Ui, view: StateView) {
    let len = view.your_hand.len();
    if ui.sel >= len && len > 0 {
        ui.sel = len - 1;
    }
    if view.your_turn && (!ui.prev_turn || !view.playable.contains(&ui.sel)) {
        // Preferimos una carta normal antes que un comodín (evita el paso extra
        // de elegir color); si solo hay comodines, tomamos el primero jugable.
        let pick = view
            .playable
            .iter()
            .find(|&&i| view.your_hand.get(i).map(|c| c.color.is_some()).unwrap_or(false))
            .or_else(|| view.playable.first());
        if let Some(&first) = pick {
            ui.sel = first;
        }
    }
    ui.prev_turn = view.your_turn;
    ui.state = Some(view);
}

// ---------- Utilidades de ancho/centrado ----------

fn spaces(n: usize) -> String {
    " ".repeat(n)
}

/// Margen izquierdo para centrar un bloque de ancho visible `vis` en la pantalla.
fn indent(ui: &Ui, vis: usize) -> String {
    spaces(ui.width.saturating_sub(vis) / 2)
}

fn trunc(s: &str, w: usize) -> String {
    s.chars().take(w).collect()
}

fn pad_l(s: &str, w: usize) -> String {
    let n = s.chars().count();
    if n >= w { trunc(s, w) } else { format!("{}{}", s, spaces(w - n)) }
}

fn pad_r(s: &str, w: usize) -> String {
    let n = s.chars().count();
    if n >= w { trunc(s, w) } else { format!("{}{}", spaces(w - n), s) }
}

fn pad_c(s: &str, w: usize) -> String {
    let n = s.chars().count();
    if n >= w {
        return trunc(s, w);
    }
    let left = (w - n) / 2;
    format!("{}{}{}", spaces(left), s, spaces(w - n - left))
}

// ---------- Render de fotograma completo ----------

fn redraw(ui: &Ui) {
    let mut out: Vec<String> = Vec::new();

    if let Some(w) = ui.winner.clone() {
        render_gameover(ui, &w, &mut out);
    } else if !ui.started || ui.state.is_none() {
        render_lobby(ui, &mut out);
    } else {
        let s = ui.state.as_ref().unwrap().clone();
        render_table(ui, &s, &mut out);
    }

    match &ui.mode {
        Mode::Chat => {
            out.push(String::new());
            let line = format!("💬 {}▏", ui.input);
            out.push(format!("{}{}{}{}", indent(ui, line.chars().count()), BOLD, line, RESET));
            let hint = "↵ enviar · Esc cancelar";
            out.push(format!("{}{}{}{}", indent(ui, hint.len()), DIM, hint, RESET));
        }
        Mode::Wild(_) => {
            out.push(String::new());
            let label = "Elige color:";
            let swatches = format!(
                "{} R {}  {} Y {}  {} G {}  {} B {}",
                "\x1b[48;5;196m\x1b[97m", RESET,
                "\x1b[48;5;220m\x1b[30m", RESET,
                "\x1b[48;5;40m\x1b[30m", RESET,
                "\x1b[48;5;33m\x1b[97m", RESET,
            );
            let vis = label.len() + 1 + 4 * 5 + 3 * 2;
            out.push(format!("{}{}{}{}  {}", indent(ui, vis), BOLD, label, RESET, swatches));
        }
        Mode::Help => render_help(ui, &mut out),
        Mode::Normal => {}
    }

    let mut frame = String::from("\x1b[H");
    for l in &out {
        frame.push_str(l);
        frame.push_str("\x1b[K\r\n");
    }
    frame.push_str("\x1b[J");

    let mut o = std::io::stdout();
    let _ = o.write_all(frame.as_bytes());
    let _ = o.flush();
}

// ---------- Logo ----------

fn logo_lines() -> Vec<String> {
    // Tres letras de 5×5 con color de marca.
    let u = ["█   █", "█   █", "█   █", "█   █", " ███ "];
    let n = ["█   █", "██  █", "█ █ █", "█  ██", "█   █"];
    let o = [" ███ ", "█   █", "█   █", "█   █", " ███ "];
    let cu = "\x1b[38;5;196m";
    let cn = "\x1b[38;5;46m";
    let co = "\x1b[38;5;39m";
    (0..5)
        .map(|i| {
            format!(
                "{}{}{} {}{}{} {}{}{}",
                BOLD, cu, u[i], cn, n[i], RESET, co, o[i], RESET
            )
        })
        .collect()
}

fn render_logo(ui: &Ui, out: &mut Vec<String>) {
    for l in logo_lines() {
        out.push(format!("{}{}", indent(ui, 17), l));
    }
}

// ---------- Lobby ----------

fn render_lobby(ui: &Ui, out: &mut Vec<String>) {
    out.push(String::new());
    render_logo(ui, out);
    out.push(String::new());
    let sub = format!("· · ·   SALA DE ESPERA  ({}/{})   · · ·", ui.lobby.len(), ui.seats);
    out.push(format!("{}{}{}{}", indent(ui, sub.chars().count()), DIM, sub, RESET));
    out.push(String::new());

    let box_w = 36;
    out.push(format!("{}{}╭{}╮{}", indent(ui, box_w + 2), GREY, "─".repeat(box_w), RESET));
    if ui.lobby.is_empty() {
        out.push(boxed_row(ui, box_w, &format!("{}Esperando jugadores…{}", DIM, RESET), 20));
    }
    for (i, p) in ui.lobby.iter().enumerate() {
        let you = if i == ui.seat { format!("  {}(tú){}", GREEN, RESET) } else { String::new() };
        let txt = format!(" 🧑  {}{}", p, you);
        let vis = 5 + p.chars().count() + if i == ui.seat { 6 } else { 0 };
        out.push(boxed_row(ui, box_w, &txt, vis));
    }
    for _ in ui.lobby.len()..ui.seats {
        out.push(boxed_row(ui, box_w, &format!(" {}🪑  (libre → bot){}", DIM, RESET), 17));
    }
    out.push(format!("{}{}╰{}╯{}", indent(ui, box_w + 2), GREY, "─".repeat(box_w), RESET));

    out.push(String::new());
    let go = format!("▶  Pulsa  s  para EMPEZAR");
    out.push(format!("{}{}{}{}{}", indent(ui, go.chars().count()), BOLD, GREEN, go, RESET));
    let hint = "los huecos se rellenan con bots";
    out.push(format!("{}{}{}{}", indent(ui, hint.len()), DIM, hint, RESET));
    out.push(String::new());
    footer(ui, out, "c chat   ?  ayuda   q salir");
    push_status(ui, out);
}

/// Una fila dentro de la caja del lobby (texto con ANSI y su ancho visible).
fn boxed_row(ui: &Ui, box_w: usize, content: &str, vis: usize) -> String {
    let pad = box_w.saturating_sub(vis);
    format!("{}{}│{}{}{}{}│{}", indent(ui, box_w + 2), GREY, RESET, content, spaces(pad), GREY, RESET)
}

// ---------- Fin de partida ----------

fn render_gameover(ui: &Ui, winner: &str, out: &mut Vec<String>) {
    out.push(String::new());
    render_logo(ui, out);
    out.push(String::new());
    out.push(String::new());
    let line = format!("🏆   ¡GANA {}!   🏆", winner.to_uppercase());
    out.push(format!("{}{}{}{}{}", indent(ui, line.chars().count() + 2), BOLD, YELLOW, line, RESET));
    out.push(String::new());
    let h = "Partida terminada · pulsa q para salir";
    out.push(format!("{}{}{}{}", indent(ui, h.len()), DIM, h, RESET));
    out.push(String::new());
    render_log_panels(ui, out);
}

// ---------- Mesa de juego ----------

fn render_table(ui: &Ui, s: &StateView, out: &mut Vec<String>) {
    let dir = if s.direction == 1 { "↻" } else { "↺" };
    out.push(String::new());

    // Barra de título compacta.
    let bar = format!(
        "{}{} U {}{}{} N {}{}{} O {}  {}sentido {}{}",
        BOLD, "\x1b[48;5;196m\x1b[97m", RESET,
        BOLD, "\x1b[48;5;40m\x1b[30m", RESET,
        BOLD, "\x1b[48;5;39m\x1b[97m", RESET,
        DIM, dir, RESET
    );
    out.push(format!("{}{}", indent(ui, 25), bar));
    out.push(String::new());

    // --- Rivales (paneles superiores) ---
    let opponents: Vec<(usize, &PlayerView)> =
        s.players.iter().enumerate().filter(|(i, _)| *i != s.your_seat).collect();
    render_opponents(ui, &opponents, out);
    out.push(String::new());

    // --- Zona central: mazo + descarte + color activo ---
    render_center(ui, s, out);
    out.push(String::new());

    // --- Banner de turno / UNO ---
    render_banner(ui, s, out);

    // --- Tu mano ---
    render_hand(ui, s, out);
    out.push(String::new());

    // --- Chat + registro ---
    render_log_panels(ui, out);

    // --- Pie ---
    let footer_txt = if s.can_call_uno {
        "u ¡UNO!   c chat   ?  ayuda   q salir"
    } else if !s.catchable.is_empty() {
        "k ¡PILLAR!   c chat   ?  ayuda   q salir"
    } else {
        "← → elegir · ↵ jugar · d robar · p pasar · c chat · q salir"
    };
    footer(ui, out, footer_txt);
    push_status(ui, out);
}

fn render_opponents(ui: &Ui, opp: &[(usize, &PlayerView)], out: &mut Vec<String>) {
    const W: usize = 16; // ancho interior del panel
    let gap = "  ";
    let n = opp.len();
    if n == 0 {
        return;
    }
    let total = n * (W + 2) + (n - 1) * gap.len();
    let pad = indent(ui, total);

    let mut rows = vec![pad.clone(), pad.clone(), pad.clone(), pad];
    for (k, (_, p)) in opp.iter().enumerate() {
        let bc = if p.is_current {
            format!("{}{}", BOLD, GREEN)
        } else if p.vulnerable {
            RED.to_string()
        } else {
            GREY.to_string()
        };
        let marker = if p.is_current { "▸" } else { " " };
        let kind = if p.is_bot { "🤖" } else if !p.connected { "💤" } else { "🧑" };
        // Línea 1: marcador + icono + nombre + etiqueta de estado.
        let tag = if p.vulnerable {
            format!("{}PILLA{}", RED, RESET)
        } else if p.count == 1 {
            format!("{}UNO{}", YELLOW, RESET)
        } else if p.is_bot {
            format!("{}CPU{}", DIM, RESET)
        } else {
            format!("{}JUG{}", DIM, RESET)
        };
        let tag_vis = if p.vulnerable { 5 } else if p.count == 1 { 3 } else { 3 };
        let name = pad_l(&trunc(&p.name, 6), 6);
        // marcador(1)+sp+icono(2)+sp+nombre(6)+sp+tag = 1+1+2+1+6+1+tag_vis
        let used = 1 + 1 + 2 + 1 + 6 + 1 + tag_vis;
        let l1 = format!("{} {} {}{}{} {}{}", marker, kind, WHITE, name, RESET, tag, spaces(W.saturating_sub(used)));
        // Línea 2: dorsos + cuenta.
        let backs = "▮".repeat(p.count.min(8));
        let info = format!(" {} ×{}", backs, p.count);
        let info_vis = 1 + p.count.min(8) + 2 + p.count.to_string().len();
        let l2 = format!("{}{}{}{}", DIM, info, RESET, spaces(W.saturating_sub(info_vis)));

        rows[0].push_str(&format!("{}╭{}╮{}", bc, "─".repeat(W), RESET));
        rows[1].push_str(&format!("{}│{}{}{}│{}", bc, RESET, l1, bc, RESET));
        rows[2].push_str(&format!("{}│{}{}{}│{}", bc, RESET, l2, bc, RESET));
        rows[3].push_str(&format!("{}╰{}╯{}", bc, "─".repeat(W), RESET));
        if k + 1 < n {
            for r in rows.iter_mut() {
                r.push_str(gap);
            }
        }
    }
    out.extend(rows);
}

fn render_center(ui: &Ui, s: &StateView, out: &mut Vec<String>) {
    let back = render_back_card();
    let top = render_big_card(&s.top, true, false);
    let gap = 6;
    let block = CARD_OUT + gap + CARD_OUT;
    let pad = indent(ui, block);

    // Etiquetas alineadas sobre cada montón (MAZO sobre el dorso, DESCARTE
    // sobre la carta superior, separados por el hueco entre cartas).
    out.push(format!(
        "{}{}MAZO{}{}{}DESCARTE{}",
        pad, BOLD, RESET,
        spaces(CARD_OUT - 4 + gap),
        BOLD, RESET
    ));
    for i in 0..5 {
        out.push(format!("{}{}{}{}", pad, back[i], spaces(gap), top[i]));
    }
    // Color activo + mazo restante.
    let swatch = color_swatch(&s.active_color);
    let line = format!("{}{} cartas en el mazo{}      COLOR  {}", DIM, s.draw_pile, RESET, swatch);
    let vis = s.draw_pile.to_string().len() + 17 + 6 + 9 + 8;
    out.push(format!("{}{}", indent(ui, vis), line));
}

fn render_banner(ui: &Ui, s: &StateView, out: &mut Vec<String>) {
    if s.can_call_uno {
        let t = " ¡PULSA  U  PARA CANTAR UNO! ";
        out.push(format!(
            "{}{}{}{}{}",
            indent(ui, t.chars().count()),
            "\x1b[48;5;196m\x1b[97m", BOLD, t, RESET
        ));
    } else if !s.catchable.is_empty() {
        let t = " Alguien olvidó cantar UNO — pulsa  K  para pillar ";
        out.push(format!(
            "{}{}{}{}{}",
            indent(ui, t.chars().count()),
            "\x1b[48;5;220m\x1b[30m", BOLD, t, RESET
        ));
    } else if s.your_turn {
        let t = if s.has_drawn {
            "➤ Robaste: juega esa carta o pulsa  p  para pasar"
        } else {
            "➤ ¡TU TURNO! elige una carta y pulsa ↵, o  d  para robar"
        };
        out.push(format!("{}{}{}{}{}", indent(ui, t.chars().count()), BOLD, GREEN, t, RESET));
    } else {
        let cur = s.players.iter().find(|p| p.is_current).map(|p| p.name.as_str()).unwrap_or("");
        let t = format!("Esperando a {}…", cur);
        out.push(format!("{}{}{}{}", indent(ui, t.chars().count()), DIM, t, RESET));
    }
    out.push(String::new());
}

fn push_status(ui: &Ui, out: &mut Vec<String>) {
    if !ui.status.is_empty() {
        out.push(String::new());
        // Sin centrar (puede contener color): leve margen.
        out.push(format!("  {}", ui.status));
    }
}

fn footer(ui: &Ui, out: &mut Vec<String>, txt: &str) {
    out.push(format!("{}{}{}{}", indent(ui, txt.chars().count()), DIM, txt, RESET));
}

fn render_log_panels(ui: &Ui, out: &mut Vec<String>) {
    let width = 50usize;
    let pad = indent(ui, width);
    out.push(format!("{}{}REGISTRO{}", pad, BOLD, RESET));
    let recent: Vec<&String> = ui.log.iter().rev().take(4).collect();
    if recent.is_empty() {
        out.push(format!("{}{}—{}", pad, DIM, RESET));
    }
    for l in recent.iter().rev() {
        out.push(format!("{}{}· {}{}", pad, DIM, trunc(l, width - 2), RESET));
    }
    if !ui.chat.is_empty() {
        out.push(format!("{}{}CHAT{}", pad, BOLD, RESET));
        for l in ui.chat.iter().rev().take(3).collect::<Vec<_>>().iter().rev() {
            out.push(format!("{}{}{}{}", pad, CYAN, trunc(l, width), RESET));
        }
    }
}

// ---------- Cartas grandes ----------

fn palette(color: &Option<String>, vivid: bool) -> (String, &'static str) {
    let code = match (color.as_deref(), vivid) {
        (Some("red"), true) => 196,
        (Some("red"), false) => 88,
        (Some("yellow"), true) => 220,
        (Some("yellow"), false) => 94,
        (Some("green"), true) => 40,
        (Some("green"), false) => 22,
        (Some("blue"), true) => 33,
        (Some("blue"), false) => 18,
        (_, true) => 53,
        (_, false) => 236,
    };
    let fg = match color.as_deref() {
        Some("yellow") | Some("green") if vivid => "\x1b[30m",
        _ if vivid => WHITE,
        _ => "\x1b[38;5;245m",
    };
    (format!("\x1b[48;5;{}m", code), fg)
}

fn glyphs(text: &str) -> (String, String) {
    match text {
        "Skip" => ("⊘".to_string(), "S".to_string()),
        "Rev" => ("⇄".to_string(), "R".to_string()),
        "+2" => ("+2".to_string(), "+2".to_string()),
        "Wild" => ("★".to_string(), "W".to_string()),
        "+4" => ("+4".to_string(), "+4".to_string()),
        n => (n.to_string(), n.to_string()),
    }
}

/// Las 5 líneas de una carta grande.
fn render_big_card(c: &CardView, vivid: bool, selected: bool) -> Vec<String> {
    let (bg, fg) = palette(&c.color, vivid);
    let (sym, corner) = glyphs(&c.text);
    let (tl, tr, bl, br, h, v) = if selected {
        ('╔', '╗', '╚', '╝', '═', '║')
    } else {
        ('╭', '╮', '╰', '╯', '─', '│')
    };
    let edge = if selected { format!("{}{}", BOLD, WHITE) } else { fg.to_string() };
    let hbar = h.to_string().repeat(CARD_W);
    let top = format!("{}{}{}{}{}{}", bg, edge, tl, hbar, tr, RESET);
    let l1 = format!("{}{}{}{}{}{}{}{}", bg, edge, v, fg, pad_l(&corner, CARD_W), edge, v, RESET);
    let l2 = format!("{}{}{}{}{}{}{}{}", bg, edge, v, fg, pad_c(&sym, CARD_W), edge, v, RESET);
    let l3 = format!("{}{}{}{}{}{}{}{}", bg, edge, v, fg, pad_r(&corner, CARD_W), edge, v, RESET);
    let bot = format!("{}{}{}{}{}{}", bg, edge, bl, hbar, br, RESET);
    vec![top, l1, l2, l3, bot]
}

/// Carta boca abajo (mazo).
fn render_back_card() -> Vec<String> {
    let bg = "\x1b[48;5;88m";
    let fg = "\x1b[38;5;230m";
    vec![
        format!("{}{}╭{}╮{}", bg, fg, "─".repeat(CARD_W), RESET),
        format!("{}{}│▞▚▞▚▞│{}", bg, fg, RESET),
        format!("{}{}{}│ UNO │{}", bg, BOLD, fg, RESET),
        format!("{}{}│▚▞▚▞▚│{}", bg, fg, RESET),
        format!("{}{}╰{}╯{}", bg, fg, "─".repeat(CARD_W), RESET),
    ]
}

fn color_swatch(tag: &str) -> String {
    let (fg, name) = match tag {
        "red" => (RED, "ROJO"),
        "yellow" => (YELLOW, "AMARILLO"),
        "green" => (GREEN, "VERDE"),
        "blue" => ("\x1b[38;5;39m", "AZUL"),
        _ => (WHITE, "?"),
    };
    format!("{}{}●{} {}{}{}", BOLD, fg, RESET, BOLD, name, RESET)
}

/// Pinta la mano: carta seleccionada "levantada", índices y marcas.
fn render_hand(ui: &Ui, s: &StateView, out: &mut Vec<String>) {
    if s.your_hand.is_empty() {
        let t = "(mano vacía)";
        out.push(format!("{}{}{}{}", indent(ui, t.len()), DIM, t, RESET));
        return;
    }
    let per_row = ((ui.width.saturating_sub(2)) / CARD_STEP).max(1);
    let blank = spaces(CARD_OUT);
    for (chunk_i, chunk) in s.your_hand.chunks(per_row).enumerate() {
        let base = chunk_i * per_row;
        let vis = chunk.len() * CARD_OUT + (chunk.len().saturating_sub(1));
        let pad = indent(ui, vis);

        // 6 filas: la carta seleccionada se eleva una fila.
        let mut rows = vec![pad.clone(); 6];
        let mut idx = pad.clone();
        for (j, c) in chunk.iter().enumerate() {
            let i = base + j;
            let selected = i == ui.sel;
            let vivid = !s.your_turn || s.playable.contains(&i);
            let card = render_big_card(c, vivid, selected);
            let off = if selected { 0 } else { 1 };
            for r in 0..6 {
                if r >= off && r < off + 5 {
                    rows[r].push_str(&card[r - off]);
                } else {
                    rows[r].push_str(&blank);
                }
                rows[r].push(' ');
            }
            let n = i + 1;
            let star = if s.your_turn && s.playable.contains(&i) { "*" } else { "" };
            let plain = format!("{}{}{}", if selected { "▲" } else { "" }, n, star);
            let styled = if selected {
                format!("{}{}{}{}", BOLD, GREEN, plain, RESET)
            } else {
                format!("{}{}{}", DIM, plain, RESET)
            };
            idx.push_str(&pad_c_styled(&styled, plain.chars().count(), CARD_OUT));
            idx.push(' ');
        }
        out.extend(rows);
        out.push(idx);
    }
    if s.your_turn {
        let t = "* = jugable";
        out.push(format!("{}{}{}{}", indent(ui, t.len()), DIM, t, RESET));
    }
}

/// Centra texto con ANSI conociendo su ancho visible.
fn pad_c_styled(styled: &str, vis: usize, w: usize) -> String {
    if vis >= w {
        return styled.to_string();
    }
    let left = (w - vis) / 2;
    format!("{}{}{}", spaces(left), styled, spaces(w - vis - left))
}

fn render_help(ui: &Ui, out: &mut Vec<String>) {
    out.push(String::new());
    let rows = [
        ("← → ↑ ↓", "mover la selección entre tus cartas"),
        ("1-9", "seleccionar la carta n directamente"),
        ("↵ / espacio", "jugar la carta seleccionada"),
        ("R Y G B", "elegir color al jugar un comodín"),
        ("u", "cantar ¡UNO! cuando te queda 1 carta"),
        ("k", "pillar a un rival que olvidó cantar UNO"),
        ("d / p", "robar una carta / pasar (tras robar)"),
        ("s", "empezar la partida (en la sala)"),
        ("c", "chatear"),
        ("m", "silenciar / activar el sonido"),
        ("q", "salir"),
    ];
    let title = "── AYUDA ──";
    out.push(format!("{}{}{}{}", indent(ui, title.chars().count()), BOLD, title, RESET));
    out.push(String::new());
    for (k, d) in rows {
        let line = format!("{}{:>12}{}  {}", BOLD, k, RESET, d);
        out.push(format!("{}{}", indent(ui, 12 + 2 + d.len()), line));
    }
    out.push(String::new());
    let h = "(pulsa cualquier tecla para cerrar)";
    out.push(format!("{}{}{}{}", indent(ui, h.len()), DIM, h, RESET));
}

// ---------- Modo crudo del terminal (vía stty) ----------

struct RawGuard {
    saved: String,
}

impl RawGuard {
    fn enable() -> Option<RawGuard> {
        let saved = Command::new("stty").arg("-g").stdin(Stdio::inherit()).output().ok()?;
        if !saved.status.success() {
            return None;
        }
        let saved = String::from_utf8_lossy(&saved.stdout).trim().to_string();
        let ok = Command::new("stty")
            .args(["-icanon", "-echo", "-isig", "min", "1", "time", "0"])
            .stdin(Stdio::inherit())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !ok {
            return None;
        }
        Some(RawGuard { saved })
    }
}

impl Drop for RawGuard {
    fn drop(&mut self) {
        let mut out = std::io::stdout();
        let _ = out.write_all(ALT_LEAVE.as_bytes());
        let _ = out.flush();
        let _ = Command::new("stty").arg(&self.saved).stdin(Stdio::inherit()).status();
    }
}

fn term_width() -> usize {
    Command::new("stty")
        .arg("size")
        .stdin(Stdio::inherit())
        .output()
        .ok()
        .and_then(|o| {
            let s = String::from_utf8_lossy(&o.stdout);
            s.split_whitespace().nth(1).and_then(|c| c.parse::<usize>().ok())
        })
        .filter(|&w| w >= 30)
        .unwrap_or(90)
}

// ---------- Modo de respaldo (sin terminal interactivo) ----------

fn fallback_run(reader: TcpStream) -> std::io::Result<()> {
    use std::io::{BufRead as _, BufReader};
    let reader = BufReader::new(reader);
    for line in reader.lines() {
        let line = line?;
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Ok(msg) = serde_json::from_str::<ServerMsg>(line) {
            match msg {
                ServerMsg::Log { lines } => for l in lines { println!("{}", l); },
                ServerMsg::Info { msg } => println!("{}", msg),
                ServerMsg::Error { msg } => println!("ERROR: {}", msg),
                ServerMsg::GameOver { winner } => println!("GANADOR: {}", winner),
                _ => {}
            }
        }
    }
    Ok(())
}
