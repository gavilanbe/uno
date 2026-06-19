//! Mensajes JSON intercambiados entre servidor y cliente (uno por línea).

use serde::{Deserialize, Serialize};

use crate::card::{Card, Kind};
use crate::game::Game;

/// Vista de una carta enviada al cliente (color + texto a pintar).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CardView {
    pub color: Option<String>, // "red"/"yellow"/"green"/"blue" o null (comodín)
    pub text: String,          // "5", "Skip", "Rev", "+2", "Wild", "+4"
}

impl CardView {
    pub fn of(card: &Card) -> CardView {
        let text = match card.kind {
            Kind::Number(n) => n.to_string(),
            Kind::Skip => "Skip".to_string(),
            Kind::Reverse => "Rev".to_string(),
            Kind::DrawTwo => "+2".to_string(),
            Kind::Wild => "Wild".to_string(),
            Kind::WildDrawFour => "+4".to_string(),
        };
        CardView {
            color: card.color.map(|c| c.tag().to_string()),
            text,
        }
    }
}

/// Vista pública de un jugador.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayerView {
    pub name: String,
    pub count: usize,
    pub is_bot: bool,
    pub connected: bool,
    pub is_current: bool,
    /// Tiene una carta y todavía no ha cantado UNO → se le puede pillar.
    pub vulnerable: bool,
}

/// Estado completo enviado a un cliente concreto.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StateView {
    pub players: Vec<PlayerView>,
    pub top: CardView,
    pub active_color: String,
    pub direction: i8,
    pub draw_pile: usize,
    pub your_seat: usize,
    pub your_hand: Vec<CardView>,
    pub your_turn: bool,
    pub has_drawn: bool,
    pub playable: Vec<usize>,
    /// Tienes una carta y aún no has cantado UNO: deberías pulsar la tecla.
    pub can_call_uno: bool,
    /// Asientos rivales a los que puedes pillar sin UNO.
    pub catchable: Vec<usize>,
}

impl StateView {
    /// Construye la vista para el jugador en `seat`.
    pub fn build(game: &Game, seat: usize) -> StateView {
        let players = game
            .players
            .iter()
            .enumerate()
            .map(|(i, p)| PlayerView {
                name: p.name.clone(),
                count: p.hand.len(),
                is_bot: p.is_bot,
                connected: p.connected,
                is_current: i == game.current && game.winner.is_none(),
                vulnerable: game.is_vulnerable(i),
            })
            .collect();

        let your_turn = seat == game.current && game.winner.is_none();
        let can_call_uno = game.is_vulnerable(seat);
        let catchable: Vec<usize> = (0..game.players.len())
            .filter(|&i| i != seat && game.is_vulnerable(i))
            .collect();

        StateView {
            players,
            top: CardView::of(game.top()),
            active_color: game.active_color.tag().to_string(),
            direction: game.direction,
            draw_pile: game.draw_pile.len(),
            your_seat: seat,
            your_hand: game.players[seat].hand.iter().map(CardView::of).collect(),
            your_turn,
            has_drawn: game.has_drawn && your_turn,
            playable: if your_turn {
                game.playable_indices(seat)
            } else {
                Vec::new()
            },
            can_call_uno,
            catchable,
        }
    }
}

/// Mensajes del servidor hacia el cliente.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum ServerMsg {
    Welcome { seat: usize, name: String },
    Lobby { players: Vec<String>, seats: usize, started: bool },
    State { view: StateView },
    Log { lines: Vec<String> },
    Info { msg: String },
    Error { msg: String },
    GameOver { winner: String },
}

/// Mensajes del cliente hacia el servidor.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum ClientMsg {
    Join { name: String },
    Start,
    Play { card: usize, color: Option<String> },
    Draw,
    Pass,
    Chat { msg: String },
    /// Canta "¡UNO!" cuando te queda una carta.
    Uno,
    /// Pilla a un rival que se quedó con una carta sin cantar UNO.
    Catch,
}

/// Serializa un mensaje a una línea JSON terminada en '\n'.
pub fn encode<T: Serialize>(msg: &T) -> String {
    let mut s = serde_json::to_string(msg).unwrap_or_else(|_| "{}".to_string());
    s.push('\n');
    s
}
