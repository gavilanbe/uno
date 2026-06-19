//! Estrategia simple para los jugadores controlados por la máquina.

use crate::card::{Card, Color, Kind};
use crate::game::Game;

/// Acción que decide un bot.
pub enum BotAction {
    Play { idx: usize, color: Option<Color> },
    Draw,
    Pass,
}

/// Decide la jugada del bot en el asiento `seat` (que debe ser el actual).
pub fn decide(game: &Game, seat: usize) -> BotAction {
    let playable = game.playable_indices(seat);

    if playable.is_empty() {
        // Si ya robó este turno y sigue sin poder jugar, pasa; si no, roba.
        return if game.has_drawn {
            BotAction::Pass
        } else {
            BotAction::Draw
        };
    }

    let hand = &game.players[seat].hand;

    // Cuenta de colores en mano (para elegir color de comodín y preferencias).
    let best_color = most_common_color(hand);

    // Puntúa cada carta jugable; elige la de mayor puntuación.
    let mut best_idx = playable[0];
    let mut best_score = i32::MIN;
    for &i in &playable {
        let c = &hand[i];
        let score = score_card(c, best_color);
        if score > best_score {
            best_score = score;
            best_idx = i;
        }
    }

    let chosen = if hand[best_idx].kind.is_wild() {
        Some(best_color)
    } else {
        None
    };

    BotAction::Play {
        idx: best_idx,
        color: chosen,
    }
}

/// Color más frecuente en la mano (ignora comodines). Rojo por defecto.
fn most_common_color(hand: &[Card]) -> Color {
    let mut counts = [0u32; 4];
    for c in hand {
        if let Some(col) = c.color {
            counts[color_index(col)] += 1;
        }
    }
    let mut best = 0;
    for i in 1..4 {
        if counts[i] > counts[best] {
            best = i;
        }
    }
    Color::ALL[best]
}

fn color_index(c: Color) -> usize {
    match c {
        Color::Red => 0,
        Color::Yellow => 1,
        Color::Green => 2,
        Color::Blue => 3,
    }
}

/// Heurística: gasta primero cartas de acción y números altos; reserva comodines.
fn score_card(c: &Card, preferred: Color) -> i32 {
    let mut s = match c.kind {
        Kind::DrawTwo => 60,
        Kind::Skip => 55,
        Kind::Reverse => 50,
        Kind::Number(n) => 10 + n as i32,
        Kind::WildDrawFour => 5, // reservar para cuando haga falta
        Kind::Wild => 1,
    };
    // Pequeño bonus si conserva el color preferido (mantiene opciones).
    if c.color == Some(preferred) {
        s += 3;
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::{Game, Outcome, Player};

    /// Una partida controlada por bots debe terminar siempre con ganador.
    #[test]
    fn bots_finish_a_full_game() {
        for seed in 1..40u64 {
            let players = vec![
                Player::new("Bot1".into(), true),
                Player::new("Bot2".into(), true),
                Player::new("Bot3".into(), true),
                Player::new("Bot4".into(), true),
            ];
            let mut g = Game::new(players, seed);
            let mut safety = 0;
            while g.winner.is_none() {
                safety += 1;
                assert!(safety < 100_000, "no termina (seed {})", seed);
                let cur = g.current;
                let out = match decide(&g, cur) {
                    BotAction::Play { idx, color } => g.play(cur, idx, color),
                    BotAction::Draw => g.draw(cur),
                    BotAction::Pass => g.pass(cur),
                };
                if let Outcome::Invalid(e) = out {
                    panic!("jugada invalida del bot (seed {}): {}", seed, e);
                }
            }
            assert!(g.players[g.winner.unwrap()].hand.is_empty());
        }
    }
}
