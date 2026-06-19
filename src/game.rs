//! Estado y reglas del juego de UNO.

use crate::card::{build_deck, Card, Color, Kind, Rng};

pub struct Player {
    pub name: String,
    pub hand: Vec<Card>,
    pub is_bot: bool,
    pub connected: bool,
    /// `false` cuando el jugador tiene 1 carta y todavía no ha gritado "¡UNO!".
    pub said_uno: bool,
}

impl Player {
    pub fn new(name: String, is_bot: bool) -> Player {
        Player {
            name,
            hand: Vec::new(),
            is_bot,
            connected: true,
            said_uno: true,
        }
    }
}

/// Resultado de aplicar una acción a la partida.
pub enum Outcome {
    /// La jugada/robo fue válida; lista de mensajes para el registro.
    Ok(Vec<String>),
    /// Jugada inválida (mensaje de error para el cliente).
    Invalid(String),
}

pub struct Game {
    pub players: Vec<Player>,
    pub draw_pile: Vec<Card>,
    pub discard: Vec<Card>,
    pub active_color: Color,
    pub current: usize,
    pub direction: i8, // +1 o -1
    pub has_drawn: bool,
    pub winner: Option<usize>,
    pub log: Vec<String>,
    rng: Rng,
}

impl Game {
    /// Crea y reparte una nueva partida.
    pub fn new(players: Vec<Player>, seed: u64) -> Game {
        let mut rng = Rng::new(seed);
        let mut deck = build_deck();
        rng.shuffle(&mut deck);

        let mut players = players;
        for p in players.iter_mut() {
            for _ in 0..7 {
                if let Some(c) = deck.pop() {
                    p.hand.push(c);
                }
            }
        }

        // Voltea la primera carta. Si es comodín, la reinserta y prueba otra.
        let mut first = deck.pop().expect("mazo vacío");
        while first.kind.is_wild() {
            let idx = rng.below(deck.len());
            deck.insert(idx, first);
            first = deck.pop().expect("mazo vacío");
        }
        let active_color = first.color.unwrap_or(Color::Red);

        let mut game = Game {
            players,
            draw_pile: deck,
            discard: vec![first],
            active_color,
            current: 0,
            direction: 1,
            has_drawn: false,
            winner: None,
            log: Vec::new(),
            rng,
        };

        // Efecto de la carta inicial sobre el primer jugador (regla común).
        game.apply_starting_effect();
        game
    }

    fn apply_starting_effect(&mut self) {
        let top = *self.top();
        match top.kind {
            Kind::Skip => {
                self.log.push(format!(
                    "Carta inicial Skip: {} pierde el turno",
                    self.players[self.current].name
                ));
                self.advance(1);
            }
            Kind::Reverse => {
                self.direction = -self.direction;
                self.log.push("Carta inicial Reverse: cambia el sentido".into());
                if self.players.len() == 2 {
                    // En 2 jugadores el reverse actúa como skip.
                    self.advance(1);
                }
            }
            Kind::DrawTwo => {
                let p = self.current;
                self.draw_cards(p, 2);
                self.log.push(format!(
                    "Carta inicial +2: {} roba 2 y pierde el turno",
                    self.players[p].name
                ));
                self.advance(1);
            }
            _ => {}
        }
    }

    pub fn top(&self) -> &Card {
        self.discard.last().expect("descarte vacío")
    }

    pub fn player_count(&self) -> usize {
        self.players.len()
    }

    /// Índice del siguiente jugador en el sentido actual, `steps` pasos.
    fn peek_next(&self, from: usize, steps: i32) -> usize {
        let n = self.players.len() as i32;
        let mut idx = from as i32;
        for _ in 0..steps {
            idx = (idx + self.direction as i32).rem_euclid(n);
        }
        idx as usize
    }

    /// Avanza el turno `steps` pasos en el sentido actual.
    fn advance(&mut self, steps: i32) {
        self.current = self.peek_next(self.current, steps);
        self.has_drawn = false;
    }

    /// ¿Es jugable esta carta sobre el descarte actual?
    pub fn is_playable(&self, card: &Card) -> bool {
        if card.kind.is_wild() {
            return true;
        }
        if card.color == Some(self.active_color) {
            return true;
        }
        let top = self.top();
        match (card.kind, top.kind) {
            (Kind::Number(a), Kind::Number(b)) => a == b,
            (Kind::Skip, Kind::Skip) => true,
            (Kind::Reverse, Kind::Reverse) => true,
            (Kind::DrawTwo, Kind::DrawTwo) => true,
            _ => false,
        }
    }

    /// Índices de cartas jugables de la mano de un jugador.
    pub fn playable_indices(&self, seat: usize) -> Vec<usize> {
        self.players[seat]
            .hand
            .iter()
            .enumerate()
            .filter(|(_, c)| self.is_playable(c))
            .map(|(i, _)| i)
            .collect()
    }

    /// Reabastece el mazo barajando el descarte (menos la carta superior).
    fn refill_if_needed(&mut self) {
        if !self.draw_pile.is_empty() {
            return;
        }
        if self.discard.len() <= 1 {
            return; // no hay nada que reciclar
        }
        let top = self.discard.pop().unwrap();
        let mut recycled: Vec<Card> = self.discard.drain(..).collect();
        // Las comodines vuelven sin color asignado.
        for c in recycled.iter_mut() {
            if c.kind.is_wild() {
                c.color = None;
            }
        }
        self.rng.shuffle(&mut recycled);
        self.draw_pile = recycled;
        self.discard.push(top);
        self.log.push("Mazo reabastecido desde el descarte".into());
    }

    /// Hace que un jugador robe `n` cartas.
    fn draw_cards(&mut self, seat: usize, n: usize) {
        for _ in 0..n {
            self.refill_if_needed();
            if let Some(c) = self.draw_pile.pop() {
                self.players[seat].hand.push(c);
            } else {
                break; // sin cartas disponibles
            }
        }
        // Tras robar ya no está "a una carta sin cantar".
        self.refresh_uno_flag(seat);
    }

    /// Mantiene la invariante de UNO: `said_uno` solo es relevante (false) cuando
    /// al jugador le queda exactamente una carta y aún no la ha cantado.
    fn refresh_uno_flag(&mut self, seat: usize) {
        if self.players[seat].hand.len() != 1 {
            self.players[seat].said_uno = true;
        }
    }

    /// ¿Está el jugador "pillable"? (una carta y sin cantar UNO).
    pub fn is_vulnerable(&self, seat: usize) -> bool {
        self.winner.is_none()
            && seat < self.players.len()
            && self.players[seat].hand.len() == 1
            && !self.players[seat].said_uno
    }

    /// El jugador canta "¡UNO!". Solo válido con una carta en mano.
    pub fn call_uno(&mut self, seat: usize) -> Outcome {
        if self.winner.is_some() {
            return Outcome::Invalid("La partida ya terminó".into());
        }
        if seat >= self.players.len() || self.players[seat].hand.len() != 1 {
            return Outcome::Invalid("Solo puedes decir UNO cuando te queda una carta".into());
        }
        if self.players[seat].said_uno {
            return Outcome::Invalid("Ya cantaste UNO".into());
        }
        self.players[seat].said_uno = true;
        let msg = format!("¡{} canta UNO! 🟡", self.players[seat].name);
        self.log.push(msg.clone());
        Outcome::Ok(vec![msg])
    }

    /// ¿El bot se acuerda de cantar UNO esta vez? (~75% sí). Si lo olvida, los
    /// rivales pueden pillarlo. Consume el PRNG del juego.
    pub fn bot_remembers_uno(&mut self) -> bool {
        self.rng.below(100) >= 25
    }

    /// Alguien pilla a `target` sin cantar UNO: roba 2 de penalización.
    /// Devuelve `true` si la captura fue válida.
    pub fn catch_uno(&mut self, target: usize) -> bool {
        if !self.is_vulnerable(target) {
            return false;
        }
        self.draw_cards(target, 2); // refresh_uno_flag deja said_uno=true
        true
    }

    /// Acción: el jugador `seat` juega la carta de índice `idx` en su mano.
    /// `chosen` es el color elegido para comodines.
    pub fn play(&mut self, seat: usize, idx: usize, chosen: Option<Color>) -> Outcome {
        if self.winner.is_some() {
            return Outcome::Invalid("La partida ya terminó".into());
        }
        if seat != self.current {
            return Outcome::Invalid("No es tu turno".into());
        }
        if idx >= self.players[seat].hand.len() {
            return Outcome::Invalid("Índice de carta inválido".into());
        }
        let card = self.players[seat].hand[idx];
        if !self.is_playable(&card) {
            return Outcome::Invalid("Esa carta no se puede jugar ahora".into());
        }
        if card.kind.is_wild() && chosen.is_none() {
            return Outcome::Invalid("Debes elegir un color para el comodín".into());
        }

        // Retira la carta de la mano.
        let mut card = self.players[seat].hand.remove(idx);
        let mut msgs = Vec::new();
        let pname = self.players[seat].name.clone();

        // Determina el color activo resultante.
        if card.kind.is_wild() {
            let col = chosen.unwrap();
            card.color = Some(col);
            self.active_color = col;
        } else {
            self.active_color = card.color.unwrap();
        }
        self.discard.push(card);

        msgs.push(format!("{} juega {}", pname, describe_card(&card)));

        // ¿Ganó?
        if self.players[seat].hand.is_empty() {
            self.winner = Some(seat);
            msgs.push(format!("🎉 ¡{} se queda sin cartas y GANA!", pname));
            self.log.extend(msgs.clone());
            return Outcome::Ok(msgs);
        }

        // Si baja a una carta, queda "a una carta sin cantar": deberá gritar
        // UNO o lo pillarán. (Los bots lo cantan solos en el servidor.)
        if self.players[seat].hand.len() == 1 {
            self.players[seat].said_uno = false;
        }

        // Efectos.
        match card.kind {
            Kind::Skip => {
                let victim = self.peek_next(seat, 1);
                msgs.push(format!("{} pierde el turno", self.players[victim].name));
                self.advance(2);
            }
            Kind::Reverse => {
                self.direction = -self.direction;
                if self.players.len() == 2 {
                    // Actúa como skip: el mismo jugador repite.
                    msgs.push("Reverse (2 jugadores): repites turno".into());
                    // current se mantiene tras avanzar 2 en sentido invertido.
                    self.advance(2);
                } else {
                    msgs.push("Cambia el sentido del juego".into());
                    self.advance(1);
                }
            }
            Kind::DrawTwo => {
                let victim = self.peek_next(seat, 1);
                self.draw_cards(victim, 2);
                msgs.push(format!(
                    "{} roba 2 y pierde el turno",
                    self.players[victim].name
                ));
                self.advance(2);
            }
            Kind::WildDrawFour => {
                let victim = self.peek_next(seat, 1);
                self.draw_cards(victim, 4);
                msgs.push(format!(
                    "{} roba 4 y pierde el turno (color: {})",
                    self.players[victim].name,
                    self.active_color.tag()
                ));
                self.advance(2);
            }
            Kind::Wild => {
                msgs.push(format!("Color cambiado a {}", self.active_color.tag()));
                self.advance(1);
            }
            Kind::Number(_) => {
                self.advance(1);
            }
        }

        self.log.extend(msgs.clone());
        Outcome::Ok(msgs)
    }

    /// Acción: el jugador roba una carta. Si es jugable, conserva el turno
    /// (marcando `has_drawn`) para poder jugarla o pasar; si no, pasa turno.
    pub fn draw(&mut self, seat: usize) -> Outcome {
        if self.winner.is_some() {
            return Outcome::Invalid("La partida ya terminó".into());
        }
        if seat != self.current {
            return Outcome::Invalid("No es tu turno".into());
        }
        if self.has_drawn {
            return Outcome::Invalid("Ya robaste; juega la carta o pasa".into());
        }

        self.refill_if_needed();
        let drawn = match self.draw_pile.pop() {
            Some(c) => c,
            None => {
                // No hay cartas: simplemente pasa.
                let mut msgs = vec![format!("{} no puede robar (sin cartas)", self.players[seat].name)];
                self.advance(1);
                self.log.extend(msgs.clone());
                return Outcome::Ok(std::mem::take(&mut msgs));
            }
        };
        self.players[seat].hand.push(drawn);
        self.refresh_uno_flag(seat);
        let pname = self.players[seat].name.clone();
        let mut msgs = vec![format!("{} roba una carta", pname)];

        if self.is_playable(&drawn) {
            self.has_drawn = true;
            // El turno continúa: el jugador puede jugar la carta robada o pasar.
        } else {
            msgs.push(format!("{} no puede jugarla y pasa", pname));
            self.advance(1);
        }
        self.log.extend(msgs.clone());
        Outcome::Ok(msgs)
    }

    /// Acción: pasar el turno (sólo válido tras haber robado).
    pub fn pass(&mut self, seat: usize) -> Outcome {
        if self.winner.is_some() {
            return Outcome::Invalid("La partida ya terminó".into());
        }
        if seat != self.current {
            return Outcome::Invalid("No es tu turno".into());
        }
        if !self.has_drawn {
            return Outcome::Invalid("Sólo puedes pasar después de robar".into());
        }
        let msgs = vec![format!("{} pasa", self.players[seat].name)];
        self.advance(1);
        self.log.extend(msgs.clone());
        Outcome::Ok(msgs)
    }
}

/// Descripción legible de una carta para el registro.
pub fn describe_card(c: &Card) -> String {
    let color = c.color.map(|x| x.tag()).unwrap_or("comodín");
    match c.kind {
        Kind::Number(n) => format!("{} {}", color, n),
        Kind::Skip => format!("{} Skip", color),
        Kind::Reverse => format!("{} Reverse", color),
        Kind::DrawTwo => format!("{} +2", color),
        Kind::Wild => "Comodín".to_string(),
        Kind::WildDrawFour => "Comodín +4".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::card::{Card, Color, Kind};

    fn p(name: &str) -> Player { Player::new(name.to_string(), false) }

    #[test]
    fn deck_has_108_cards() {
        assert_eq!(crate::card::build_deck().len(), 108);
    }

    #[test]
    fn deal_starts_non_wild() {
        let g = Game::new(vec![p("A"), p("B"), p("C")], 42);
        assert!(!g.top().kind.is_wild());
        let total: usize = g.players.iter().map(|x| x.hand.len()).sum();
        assert!(total >= 21);
    }

    #[test]
    fn playable_rules() {
        let mut g = Game::new(vec![p("A"), p("B")], 7);
        g.discard.clear();
        g.discard.push(Card::new(Some(Color::Red), Kind::Number(5)));
        g.active_color = Color::Red;
        assert!(g.is_playable(&Card::new(Some(Color::Red), Kind::Number(9))));
        assert!(g.is_playable(&Card::new(Some(Color::Blue), Kind::Number(5))));
        assert!(g.is_playable(&Card::new(None, Kind::Wild)));
        assert!(!g.is_playable(&Card::new(Some(Color::Blue), Kind::Number(9))));
    }

    #[test]
    fn skip_jumps_a_player() {
        let mut g = Game::new(vec![p("A"), p("B"), p("C")], 3);
        g.current = 0; g.direction = 1;
        g.discard.clear();
        g.discard.push(Card::new(Some(Color::Red), Kind::Number(1)));
        g.active_color = Color::Red;
        // Dos cartas para que jugar el Skip no signifique ganar.
        g.players[0].hand = vec![Card::new(Some(Color::Red), Kind::Skip), Card::new(Some(Color::Blue), Kind::Number(8))];
        g.players[1].hand = vec![Card::new(Some(Color::Blue), Kind::Number(2))];
        g.players[2].hand = vec![Card::new(Some(Color::Green), Kind::Number(3))];
        let _ = g.play(0, 0, None);
        assert_eq!(g.current, 2);
    }

    #[test]
    fn draw_two_makes_victim_draw() {
        let mut g = Game::new(vec![p("A"), p("B")], 9);
        g.current = 0; g.direction = 1;
        g.discard.clear();
        g.discard.push(Card::new(Some(Color::Red), Kind::Number(1)));
        g.active_color = Color::Red;
        g.players[0].hand = vec![Card::new(Some(Color::Red), Kind::DrawTwo), Card::new(Some(Color::Blue), Kind::Number(2))];
        let before = g.players[1].hand.len();
        let _ = g.play(0, 0, None);
        assert_eq!(g.players[1].hand.len(), before + 2);
        assert_eq!(g.current, 0);
    }

    #[test]
    fn wild_sets_color_and_needs_color() {
        let mut g = Game::new(vec![p("A"), p("B")], 11);
        g.current = 0;
        g.players[0].hand = vec![Card::new(None, Kind::Wild), Card::new(Some(Color::Red), Kind::Number(0))];
        assert!(matches!(g.play(0, 0, None), Outcome::Invalid(_)));
        let out = g.play(0, 0, Some(Color::Green));
        assert!(matches!(out, Outcome::Ok(_)));
        assert_eq!(g.active_color, Color::Green);
    }

    #[test]
    fn emptying_hand_wins() {
        let mut g = Game::new(vec![p("A"), p("B")], 17);
        g.current = 0;
        g.discard.clear();
        g.discard.push(Card::new(Some(Color::Red), Kind::Number(1)));
        g.active_color = Color::Red;
        g.players[0].hand = vec![Card::new(Some(Color::Red), Kind::Number(7))];
        let _ = g.play(0, 0, None);
        assert_eq!(g.winner, Some(0));
    }

    #[test]
    fn dropping_to_one_card_is_vulnerable_until_uno() {
        let mut g = Game::new(vec![p("A"), p("B")], 23);
        g.current = 0; g.direction = 1;
        g.discard.clear();
        g.discard.push(Card::new(Some(Color::Red), Kind::Number(1)));
        g.active_color = Color::Red;
        g.players[0].hand = vec![
            Card::new(Some(Color::Red), Kind::Number(7)),
            Card::new(Some(Color::Blue), Kind::Number(2)),
        ];
        let _ = g.play(0, 0, None); // queda con 1 carta
        assert_eq!(g.players[0].hand.len(), 1);
        assert!(g.is_vulnerable(0), "debería ser pillable hasta cantar UNO");
        assert!(matches!(g.call_uno(0), Outcome::Ok(_)));
        assert!(!g.is_vulnerable(0), "tras cantar UNO ya no es pillable");
    }

    #[test]
    fn catch_penalizes_two_cards() {
        let mut g = Game::new(vec![p("A"), p("B")], 24);
        g.current = 0; g.direction = 1;
        g.discard.clear();
        g.discard.push(Card::new(Some(Color::Red), Kind::Number(1)));
        g.active_color = Color::Red;
        g.players[0].hand = vec![
            Card::new(Some(Color::Red), Kind::Number(7)),
            Card::new(Some(Color::Blue), Kind::Number(2)),
        ];
        let _ = g.play(0, 0, None);
        assert!(g.is_vulnerable(0));
        assert!(g.catch_uno(0), "pillar a un jugador sin UNO es válido");
        assert_eq!(g.players[0].hand.len(), 3, "roba 2 de penalización");
        assert!(!g.is_vulnerable(0));
        assert!(!g.catch_uno(0), "no se puede pillar a quien no es vulnerable");
    }

    #[test]
    fn reverse_two_players_acts_as_skip() {
        let mut g = Game::new(vec![p("A"), p("B")], 19);
        g.current = 0; g.direction = 1;
        g.discard.clear();
        g.discard.push(Card::new(Some(Color::Red), Kind::Number(1)));
        g.active_color = Color::Red;
        g.players[0].hand = vec![Card::new(Some(Color::Red), Kind::Reverse), Card::new(Some(Color::Blue), Kind::Number(2))];
        let _ = g.play(0, 0, None);
        assert_eq!(g.current, 0);
    }
}
