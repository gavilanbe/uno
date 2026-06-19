//! Definición de cartas del UNO y construcción/barajado del mazo.

use serde::{Deserialize, Serialize};

/// Los cuatro colores del UNO.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Color {
    Red,
    Yellow,
    Green,
    Blue,
}

impl Color {
    pub const ALL: [Color; 4] = [Color::Red, Color::Yellow, Color::Green, Color::Blue];

    /// Etiqueta corta para enviar por la red ("red", "green", ...).
    pub fn tag(self) -> &'static str {
        match self {
            Color::Red => "red",
            Color::Yellow => "yellow",
            Color::Green => "green",
            Color::Blue => "blue",
        }
    }

    /// Convierte una letra escrita por el usuario (r/y/g/b) o nombre en color.
    pub fn parse(s: &str) -> Option<Color> {
        match s.trim().to_lowercase().as_str() {
            "r" | "red" | "rojo" => Some(Color::Red),
            "y" | "yellow" | "amarillo" | "a" => Some(Color::Yellow),
            "g" | "green" | "verde" | "v" => Some(Color::Green),
            "b" | "blue" | "azul" | "z" => Some(Color::Blue),
            _ => None,
        }
    }
}

/// Tipo de carta.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Number(u8), // 0..=9
    Skip,
    Reverse,
    DrawTwo,
    Wild,
    WildDrawFour,
}

impl Kind {
    pub fn is_wild(self) -> bool {
        matches!(self, Kind::Wild | Kind::WildDrawFour)
    }

    /// Valor de puntos (no usado para ganar, útil para heurística de bots).
    pub fn points(self) -> u32 {
        match self {
            Kind::Number(n) => n as u32,
            Kind::Skip | Kind::Reverse | Kind::DrawTwo => 20,
            Kind::Wild | Kind::WildDrawFour => 50,
        }
    }
}

/// Una carta. Las comodines tienen `color = None` mientras están en la mano.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Card {
    pub color: Option<Color>,
    pub kind: Kind,
}

impl Card {
    pub fn new(color: Option<Color>, kind: Kind) -> Card {
        Card { color, kind }
    }

    /// Texto corto que se muestra dentro de la carta.
    pub fn label(&self) -> String {
        match self.kind {
            Kind::Number(n) => n.to_string(),
            Kind::Skip => "🚫".to_string(),
            Kind::Reverse => "⇄".to_string(),
            Kind::DrawTwo => "+2".to_string(),
            Kind::Wild => "W".to_string(),
            Kind::WildDrawFour => "+4".to_string(),
        }
    }
}

/// Construye el mazo estándar de 108 cartas.
pub fn build_deck() -> Vec<Card> {
    let mut deck = Vec::with_capacity(108);
    for &color in Color::ALL.iter() {
        let c = Some(color);
        // Un 0 por color.
        deck.push(Card::new(c, Kind::Number(0)));
        // Dos de cada 1..=9.
        for n in 1..=9 {
            deck.push(Card::new(c, Kind::Number(n)));
            deck.push(Card::new(c, Kind::Number(n)));
        }
        // Dos de cada acción de color.
        for _ in 0..2 {
            deck.push(Card::new(c, Kind::Skip));
            deck.push(Card::new(c, Kind::Reverse));
            deck.push(Card::new(c, Kind::DrawTwo));
        }
    }
    // Cuatro comodines y cuatro +4.
    for _ in 0..4 {
        deck.push(Card::new(None, Kind::Wild));
        deck.push(Card::new(None, Kind::WildDrawFour));
    }
    deck
}

/// PRNG xorshift64* — evita depender del crate `rand`.
pub struct Rng {
    state: u64,
}

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng {
            state: if seed == 0 { 0x9E3779B97F4A7C15 } else { seed },
        }
    }

    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.state = x;
        x.wrapping_mul(0x2545F4914F6CDD1D)
    }

    /// Entero en [0, n).
    pub fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % (n as u64)) as usize
    }

    /// Barajado Fisher–Yates.
    pub fn shuffle<T>(&mut self, v: &mut [T]) {
        let len = v.len();
        if len <= 1 {
            return;
        }
        for i in (1..len).rev() {
            let j = self.below(i + 1);
            v.swap(i, j);
        }
    }
}
