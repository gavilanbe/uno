# 🎴 UNO para la terminal
UNO multijugador en Rust: servidor/cliente TCP, bots que rellenan la mesa y una interfaz de terminal a todo color. Juega solo contra bots o en red con tus amigos. 🃏

## ✨ Características
- 🌐 Multijugador en red real: servidor/cliente TCP, varios jugadores desde sus propias terminales.
- 🤖 Bots con IA heurística que rellenan los asientos vacíos.
- 🎨 TUI a pantalla completa y a color: cartas con fondo de color, mano resaltada, paneles de rivales, mazo/descarte y registro+chat en vivo.
- 🔊 Banda sonora y efectos chiptune estilo Game Boy (renderizados desde MIDI con soundfont), sin dependencias para reproducir (`afplay` en macOS); pulsa `m` para silenciar.
- 📢 Mecánica de "¡UNO!": canta `u` al quedarte con una carta o te pillan (+2); pilla a los rivales despistados con `k`.
- ♻️ Reglas completas: mazo de 108 cartas, Skip, Reverse, +2, comodín y +4, reciclado del descarte, reconexión por bots.
- 🪶 Sin dependencias pesadas: sólo `serde`/`serde_json`; barajado y colores ANSI hechos a mano.

## 🚀 Cómo jugar / ejecutar
```bash
# Compilar (binario en ./target/release/uno)
cargo build --release

# Rápido, contra bots
cargo run --release -- solo            # tú + 3 bots
cargo run --release -- solo --bots 2   # tú + 2 bots
cargo run --release -- solo --mute     # sin sonido

# Multijugador en red
cargo run --release -- server --seats 4         # anfitrión (puerto 45777)
cargo run --release -- join 192.168.1.50        # cada jugador se une por IP
cargo run --release -- join 127.0.0.1 --name Ana
```
Cuando estéis listos, cualquiera escribe `/start` (o pulsa `s`): los asientos vacíos se rellenan con bots y empieza la partida.

## 🎮 Controles
- ← → (o ↑ ↓): mover la selección entre tus cartas
- 1–9: seleccionar la carta n directamente
- ↵ / espacio: jugar la carta seleccionada
- R Y G B: elegir color tras un comodín
- u: cantar ¡UNO! · k: pillar a un rival · d: robar · p: pasar
- s: empezar partida · c: chat · m: silenciar · ? ayuda · q salir

## 🛠️ Tecnología
- Rust 🦀 (edición 2021)
- `serde` / `serde_json` para el protocolo JSON servidor↔cliente
- TCP + hilos (`mpsc`) para la red; TUI en modo crudo vía `stty`
- Audio chiptune en `assets/audio/` (compuesto con `tools/compose.py`: MIDI + `fluidsynth` + soundfont de Game Boy)

## 📦 Parte de mi colección de juegos
Uno más de mis juegos de terminal hechos por afición. 🎮
