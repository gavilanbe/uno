//! Servidor TCP: lobby, partida y ejecución de turnos (humanos + bots).

use std::io::{BufRead as _, BufReader, Write as _};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::bot::{self, BotAction};
use crate::card::Color;
use crate::game::{Game, Outcome, Player};
use crate::protocol::{encode, ClientMsg, ServerMsg, StateView};

/// Ventana (en ms) que tiene un humano para cantar UNO antes de que lo pillen.
const UNO_WINDOW_MS: u64 = 3000;

/// Eventos que recibe el hilo de juego.
enum Event {
    NewConn(TcpStream),
    Action(usize, ClientMsg),
    Disconnect(usize),
    /// Se cerró la ventana para cantar UNO de `seat` (con el token dado).
    UnoTimeout(usize, u64),
}

/// Un asiento humano en el lobby/partida.
struct Seat {
    name: String,
    writer: TcpStream, // clon para escribir
    connected: bool,
}

pub fn run(port: u16, seats: usize) -> std::io::Result<()> {
    let addr = format!("0.0.0.0:{}", port);
    let listener = TcpListener::bind(&addr)?;
    println!("🎴  Servidor UNO escuchando en {}", addr);
    println!("    Mesa de {} jugadores. Esperando conexiones...", seats);
    println!("    Cualquier jugador puede escribir /start para empezar (los huecos se rellenan con bots).");

    let (tx, rx): (Sender<Event>, Receiver<Event>) = mpsc::channel();

    // Hilo aceptador.
    {
        let tx = tx.clone();
        thread::spawn(move || {
            for stream in listener.incoming() {
                match stream {
                    Ok(s) => {
                        if tx.send(Event::NewConn(s)).is_err() {
                            break;
                        }
                    }
                    Err(e) => eprintln!("error aceptando conexión: {}", e),
                }
            }
        });
    }

    let mut srv = Server {
        seats_total: seats,
        tx,
        humans: Vec::new(),
        game: None,
        uno_window: None,
        uno_token: 0,
    };
    srv.event_loop(rx);
    Ok(())
}

struct Server {
    seats_total: usize,
    tx: Sender<Event>,
    humans: Vec<Seat>,
    game: Option<Game>,
    /// Ventana de UNO abierta: (asiento, token). El token descarta timeouts viejos.
    uno_window: Option<(usize, u64)>,
    uno_token: u64,
}

impl Server {
    fn event_loop(&mut self, rx: Receiver<Event>) {
        for ev in rx {
            match ev {
                Event::NewConn(stream) => self.on_new_conn(stream),
                Event::Action(seat, msg) => self.on_action(seat, msg),
                Event::Disconnect(seat) => self.on_disconnect(seat),
                Event::UnoTimeout(seat, token) => self.on_uno_timeout(seat, token),
            }
        }
    }

    fn on_new_conn(&mut self, stream: TcpStream) {
        if self.game.is_some() {
            // Partida en curso: rechaza espectadores nuevos.
            let mut s = stream;
            let _ = s.write_all(encode(&ServerMsg::Error {
                msg: "La partida ya ha comenzado.".into(),
            }).as_bytes());
            return;
        }
        if self.humans.len() >= self.seats_total {
            let mut s = stream;
            let _ = s.write_all(encode(&ServerMsg::Error {
                msg: "La mesa está llena.".into(),
            }).as_bytes());
            return;
        }

        let seat = self.humans.len();
        let writer = match stream.try_clone() {
            Ok(w) => w,
            Err(_) => return,
        };
        let name = format!("Jugador{}", seat + 1);
        self.humans.push(Seat {
            name: name.clone(),
            writer,
            connected: true,
        });

        // Hilo lector para este socket.
        {
            let tx = self.tx.clone();
            thread::spawn(move || reader_thread(seat, stream, tx));
        }

        self.send_to(seat, &ServerMsg::Welcome { seat, name });
        self.broadcast_lobby();
    }

    fn on_action(&mut self, seat: usize, msg: ClientMsg) {
        // Acciones de lobby.
        if self.game.is_none() {
            match msg {
                ClientMsg::Join { name } => {
                    if seat < self.humans.len() {
                        let clean = name.trim();
                        if !clean.is_empty() {
                            self.humans[seat].name = clean.chars().take(16).collect();
                        }
                    }
                    self.broadcast_lobby();
                }
                ClientMsg::Start => self.start_game(),
                _ => self.send_to(seat, &ServerMsg::Error {
                    msg: "La partida aún no ha empezado.".into(),
                }),
            }
            return;
        }

        // Acciones fuera del turno que no son jugadas normales.
        match msg {
            ClientMsg::Chat { msg } => {
                let line = format!("💬 {}: {}", self.humans[seat].name, msg);
                self.broadcast_log(vec![line]);
                return;
            }
            ClientMsg::Uno => return self.on_uno_call(seat),
            ClientMsg::Catch => return self.on_catch(seat),
            ClientMsg::Join { .. } | ClientMsg::Start => return,
            _ => {}
        }

        // Acciones en partida (jugar / robar / pasar).
        let outcome = {
            let game = self.game.as_mut().unwrap();
            match msg {
                ClientMsg::Play { card, color } => {
                    let chosen = color.as_deref().and_then(Color::parse);
                    game.play(seat, card, chosen)
                }
                ClientMsg::Draw => game.draw(seat),
                ClientMsg::Pass => game.pass(seat),
                _ => return,
            }
        };

        match outcome {
            Outcome::Invalid(e) => self.send_to(seat, &ServerMsg::Error { msg: e }),
            Outcome::Ok(lines) => {
                self.broadcast_log(lines);
                // Si el humano se quedó con una carta sin cantar, abrimos la
                // ventana de UNO (los bots esperan a que cante o lo pillen).
                if self.game.as_ref().map(|g| g.is_vulnerable(seat)).unwrap_or(false) {
                    self.open_uno_window(seat);
                } else {
                    self.run_bots_and_broadcast();
                }
            }
        }
    }

    /// Un humano canta UNO.
    fn on_uno_call(&mut self, seat: usize) {
        let outcome = match self.game.as_mut() {
            Some(g) => g.call_uno(seat),
            None => return,
        };
        match outcome {
            Outcome::Ok(lines) => {
                self.broadcast_log(lines);
                // Si era la ventana de este jugador, ya está a salvo: sigue el juego.
                if matches!(self.uno_window, Some((s, _)) if s == seat) {
                    self.uno_window = None;
                    self.run_bots_and_broadcast();
                } else {
                    self.broadcast_state();
                }
            }
            Outcome::Invalid(e) => self.send_to(seat, &ServerMsg::Error { msg: e }),
        }
    }

    /// Un humano intenta pillar a un rival sin UNO.
    fn on_catch(&mut self, seat: usize) {
        let target = {
            let game = match self.game.as_ref() {
                Some(g) => g,
                None => return,
            };
            (0..game.players.len()).find(|&i| i != seat && game.is_vulnerable(i))
        };
        let target = match target {
            Some(t) => t,
            None => {
                self.send_to(seat, &ServerMsg::Info { msg: "No hay nadie a quien pillar.".into() });
                return;
            }
        };
        let (caught, tname) = {
            let game = self.game.as_mut().unwrap();
            (game.catch_uno(target), game.players[target].name.clone())
        };
        if caught {
            let by = self.humans.get(seat).map(|h| h.name.clone()).unwrap_or_else(|| "Alguien".into());
            self.broadcast_log(vec![format!("✋ {} pilla a {} sin UNO: roba 2", by, tname)]);
            if matches!(self.uno_window, Some((s, _)) if s == target) {
                self.uno_window = None;
                self.run_bots_and_broadcast();
            } else {
                self.broadcast_state();
            }
        }
    }

    /// Abre la ventana de UNO para `seat` y programa su cierre.
    fn open_uno_window(&mut self, seat: usize) {
        self.uno_token += 1;
        let token = self.uno_token;
        self.uno_window = Some((seat, token));
        self.broadcast_state();
        let tx = self.tx.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(UNO_WINDOW_MS));
            let _ = tx.send(Event::UnoTimeout(seat, token));
        });
    }

    /// Se acabó el tiempo para cantar UNO: si sigue pillable, penaliza y sigue.
    fn on_uno_timeout(&mut self, seat: usize, token: u64) {
        if self.uno_window != Some((seat, token)) {
            return; // ventana ya resuelta (cantó o lo pillaron)
        }
        self.uno_window = None;
        if let Some(game) = self.game.as_mut() {
            if game.is_vulnerable(seat) {
                let name = game.players[seat].name.clone();
                game.catch_uno(seat);
                self.broadcast_log(vec![format!("⏰ ¡{} olvidó cantar UNO! Roba 2.", name)]);
            }
        }
        self.run_bots_and_broadcast();
    }

    fn on_disconnect(&mut self, seat: usize) {
        if seat >= self.humans.len() {
            return;
        }
        self.humans[seat].connected = false;

        if let Some(game) = self.game.as_mut() {
            // Convierte al jugador en bot para que la partida continúe.
            if seat < game.players.len() {
                game.players[seat].is_bot = true;
                game.players[seat].connected = false;
            }
            let name = self.humans[seat].name.clone();
            self.broadcast_log(vec![format!("⚠️  {} se desconectó; ahora lo controla un bot", name)]);
            self.run_bots_and_broadcast();
        } else {
            self.broadcast_lobby();
        }
    }

    fn start_game(&mut self) {
        if self.game.is_some() {
            return;
        }
        let humans = self.humans.iter().filter(|h| h.connected).count();
        if humans < 1 {
            return;
        }
        let total = self.seats_total.max(2);

        let mut players: Vec<Player> = Vec::with_capacity(total);
        for h in self.humans.iter() {
            // Un humano desconectado entra ya como bot.
            players.push(Player::new(h.name.clone(), !h.connected));
        }
        let mut bot_n = 1;
        while players.len() < total {
            players.push(Player::new(format!("Bot{}", bot_n), true));
            bot_n += 1;
        }

        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x1234_5678);

        let game = Game::new(players, seed);
        self.game = Some(game);
        self.uno_window = None;

        self.broadcast(&ServerMsg::Lobby {
            players: self.game.as_ref().unwrap().players.iter().map(|p| p.name.clone()).collect(),
            seats: total,
            started: true,
        });
        self.broadcast_log(vec!["🎴 ¡Comienza la partida!".into()]);
        self.run_bots_and_broadcast();
    }

    /// Ejecuta turnos de bots hasta que toque a un humano o termine la partida,
    /// y luego envía el estado a todos.
    fn run_bots_and_broadcast(&mut self) {
        loop {
            let game = match self.game.as_mut() {
                Some(g) => g,
                None => return,
            };
            if game.winner.is_some() {
                break;
            }
            let cur = game.current;
            if !game.players[cur].is_bot {
                break;
            }

            // Envía el estado para que los humanos vean qué hace el bot, con pausa.
            self.broadcast_state();
            thread::sleep(Duration::from_millis(800));

            let game = self.game.as_mut().unwrap();
            let action = bot::decide(game, cur);
            let outcome = match action {
                BotAction::Play { idx, color } => game.play(cur, idx, color),
                BotAction::Draw => game.draw(cur),
                BotAction::Pass => game.pass(cur),
            };
            if let Outcome::Ok(lines) = outcome {
                self.broadcast_log(lines);
                // El bot, si se queda con una carta, casi siempre canta UNO…
                // pero a veces lo olvida y queda pillable.
                let msg = {
                    let g = self.game.as_mut().unwrap();
                    if g.is_vulnerable(cur) {
                        if g.bot_remembers_uno() {
                            match g.call_uno(cur) {
                                Outcome::Ok(m) => Some(m),
                                _ => None,
                            }
                        } else {
                            Some(vec![format!(
                                "{} se queda con una carta… ¿y su UNO? 🤫 (pulsa k)",
                                g.players[cur].name
                            )])
                        }
                    } else {
                        None
                    }
                };
                if let Some(m) = msg {
                    self.broadcast_log(m);
                }
            } else if let Outcome::Invalid(_) = outcome {
                // Salvaguarda: si el bot no puede actuar, fuerza robar/pasar.
                let game = self.game.as_mut().unwrap();
                let _ = game.draw(cur);
                if game.current == cur {
                    let _ = game.pass(cur);
                }
            }
        }

        self.broadcast_state();

        // ¿Fin de partida?
        if let Some(game) = self.game.as_ref() {
            if let Some(w) = game.winner {
                let winner = game.players[w].name.clone();
                self.broadcast(&ServerMsg::GameOver { winner });
            }
        }
    }

    // ---- utilidades de envío ----

    fn broadcast_lobby(&mut self) {
        let players: Vec<String> = self.humans.iter().map(|h| h.name.clone()).collect();
        self.broadcast(&ServerMsg::Lobby {
            players,
            seats: self.seats_total,
            started: false,
        });
    }

    fn broadcast_log(&mut self, lines: Vec<String>) {
        if lines.is_empty() {
            return;
        }
        self.broadcast(&ServerMsg::Log { lines });
    }

    fn broadcast_state(&mut self) {
        let game = match self.game.as_ref() {
            Some(g) => g,
            None => return,
        };
        for seat in 0..self.humans.len() {
            if !self.humans[seat].connected {
                continue;
            }
            let view = StateView::build(game, seat);
            let data = encode(&ServerMsg::State { view });
            let _ = self.humans[seat].writer.write_all(data.as_bytes());
        }
    }

    fn broadcast(&mut self, msg: &ServerMsg) {
        let data = encode(msg);
        for h in self.humans.iter_mut() {
            if h.connected {
                let _ = h.writer.write_all(data.as_bytes());
            }
        }
    }

    fn send_to(&mut self, seat: usize, msg: &ServerMsg) {
        if let Some(h) = self.humans.get_mut(seat) {
            if h.connected {
                let _ = h.writer.write_all(encode(msg).as_bytes());
            }
        }
    }
}

/// Lee líneas JSON del cliente y las reenvía como eventos.
fn reader_thread(seat: usize, stream: TcpStream, tx: Sender<Event>) {
    let reader = BufReader::new(stream);
    for line in reader.lines() {
        match line {
            Ok(l) => {
                let l = l.trim();
                if l.is_empty() {
                    continue;
                }
                match serde_json::from_str::<ClientMsg>(l) {
                    Ok(msg) => {
                        if tx.send(Event::Action(seat, msg)).is_err() {
                            break;
                        }
                    }
                    Err(_) => { /* ignora líneas mal formadas */ }
                }
            }
            Err(_) => break,
        }
    }
    let _ = tx.send(Event::Disconnect(seat));
}
