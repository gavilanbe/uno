<div align="center">

<img src="screenshot.png" alt="UNO para la terminal" width="760">

# 🎴 UNO para la terminal

**UNO multijugador en Rust: servidor/cliente TCP, bots que rellenan la mesa y una TUI a todo color.**

![Rust](https://img.shields.io/badge/Rust-000000?style=flat-square&logo=rust&logoColor=white)
![Terminal](https://img.shields.io/badge/Terminal-1a1a1a?style=flat-square&logo=gnometerminal&logoColor=white)
![serde](https://img.shields.io/badge/serde-2b2b2b?style=flat-square)
![License](https://img.shields.io/badge/License-MIT-3da639?style=flat-square)

</div>

---

## Qué es esto

Una implementación completa de **UNO** que vive en la terminal, escrita en Rust 🦀. Puedes jugar solo contra bots o montar una partida en red real —servidor/cliente TCP— donde cada jugador se conecta desde su propia terminal. La interfaz es una TUI a pantalla completa y a color: cartas con fondo de color, mano resaltada, paneles de rivales, mazo y descarte, y un registro con chat en vivo. Incluye la mecánica de cantar "¡UNO!", reglas completas (108 cartas, Skip, Reverse, +2, comodín y +4, reciclado del descarte) y banda sonora chiptune estilo Game Boy.

## 🎮 Cómo se juega

Arranca una partida `solo` (o únete a una en red), y cuando todos estéis listos cualquiera escribe `/start` o pulsa `s`: los asientos vacíos se rellenan con bots y empieza la mesa. Encadena cartas por color o número, usa las especiales y canta `u` cuando te quede una sola carta — o te pillan con un +2.

| Tecla            | Acción                                          |
|------------------|-------------------------------------------------|
| `←` `→` / `↑` `↓`| Mover la selección entre tus cartas             |
| `1`–`9`          | Seleccionar la carta n directamente             |
| `↵` / `Espacio`  | Jugar la carta seleccionada                     |
| `R` `Y` `G` `B`  | Elegir color tras un comodín                    |
| `u`              | Cantar ¡UNO! · `k` pillar a un rival            |
| `d`              | Robar · `p` pasar                               |
| `s`              | Empezar partida · `c` chat · `m` silenciar      |
| `?`              | Ayuda · `q` salir                               |

## 🚀 Cómo ejecutar

Necesitas el toolchain de **Rust** (`cargo`).

```bash
# Compilar — binario en ./target/release/uno
cargo build --release

# Rápido, contra bots
cargo run --release -- solo            # tú + 3 bots
cargo run --release -- solo --bots 2   # tú + 2 bots
cargo run --release -- solo --mute     # sin sonido

# Multijugador en red
cargo run --release -- server --seats 4    # anfitrión (puerto 45777)
cargo run --release -- join 192.168.1.50   # cada jugador se une por IP
cargo run --release -- join 127.0.0.1 --name Ana
```

## 📸 Captura

<div align="center">
<img src="screenshot.png" alt="Captura de UNO para la terminal" width="760">
</div>

## 🛠️ Bajo el capó

- **Rust** (edición 2021), sin dependencias pesadas: sólo [`serde`](https://crates.io/crates/serde) / [`serde_json`](https://crates.io/crates/serde_json) para el protocolo JSON servidor↔cliente.
- Red por **TCP + hilos** (`mpsc`); TUI en modo crudo gestionada con `stty`; barajado y colores ANSI hechos a mano.
- Bots con **IA heurística** que rellenan los asientos vacíos y permiten reconexión.
- Audio chiptune en `assets/audio/` compuesto con `tools/compose.py` (MIDI + `fluidsynth` + soundfont de Game Boy); se reproduce con `afplay` en macOS, sin dependencias de audio.
- Módulos: `server`, `client`, `protocol`, `game`, `card`, `bot` y `audio`.

## 📦 Créditos

Hecho con cariño por [@gavilanbe](https://github.com/gavilanbe). Uno más de mi colección de pequeños juegos de terminal en Rust. 🃏

## 📄 Licencia

[MIT](LICENSE)
