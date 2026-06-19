//! UNO multijugador para la terminal.
//!
//! Subcomandos:
//!   uno server [--port P] [--seats N]      Inicia un servidor (mesa de N).
//!   uno join <host> [--port P] [--name X]  Únete a una partida.
//!   uno solo [--bots N] [--name X]         Juega tú solo contra N bots.

mod audio;
mod bot;
mod card;
mod client;
mod game;
mod protocol;
mod server;

use std::thread;
use std::time::Duration;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 {
        print_usage();
        std::process::exit(1);
    }

    match args[1].as_str() {
        "server" => cmd_server(&args[2..]),
        "join" => cmd_join(&args[2..]),
        "solo" => cmd_solo(&args[2..]),
        "-h" | "--help" | "help" => print_usage(),
        other => {
            eprintln!("Subcomando desconocido: {}\n", other);
            print_usage();
            std::process::exit(1);
        }
    }
}

fn cmd_server(args: &[String]) {
    let port = get_opt(args, "--port").and_then(|s| s.parse().ok()).unwrap_or(45777);
    let seats = get_opt(args, "--seats").and_then(|s| s.parse().ok()).unwrap_or(4);
    if let Err(e) = server::run(port, seats) {
        eprintln!("Error en el servidor: {}", e);
        std::process::exit(1);
    }
}

fn cmd_join(args: &[String]) {
    // El primer argumento posicional (que no empieza por '-') es el host.
    let host = args
        .iter()
        .find(|a| !a.starts_with('-') && a.parse::<f64>().is_err())
        .cloned()
        .unwrap_or_else(|| "127.0.0.1".to_string());
    let port = get_opt(args, "--port").and_then(|s| s.parse().ok()).unwrap_or(45777);
    let name = get_opt(args, "--name");
    let audio_on = !has_flag(args, "--mute");
    if let Err(e) = client::run(&host, port, name, false, audio_on) {
        eprintln!("Error de conexión: {}", e);
        std::process::exit(1);
    }
}

fn cmd_solo(args: &[String]) {
    let bots: usize = get_opt(args, "--bots").and_then(|s| s.parse().ok()).unwrap_or(3);
    let name = get_opt(args, "--name").or(Some("Tú".to_string()));
    let port = 45778u16;
    let seats = bots + 1;

    // Arranca el servidor en un hilo en segundo plano.
    thread::spawn(move || {
        if let Err(e) = server::run(port, seats) {
            eprintln!("Error en el servidor local: {}", e);
        }
    });

    // Espera breve a que el servidor esté escuchando y conecta (con auto-start).
    thread::sleep(Duration::from_millis(300));
    let audio_on = !has_flag(args, "--mute");
    if let Err(e) = client::run("127.0.0.1", port, name, true, audio_on) {
        eprintln!("Error de conexión local: {}", e);
        std::process::exit(1);
    }
}

/// Devuelve el valor de una opción "--clave valor".
fn get_opt(args: &[String], key: &str) -> Option<String> {
    let pos = args.iter().position(|a| a == key)?;
    args.get(pos + 1).cloned()
}

/// ¿Está presente una bandera booleana como "--mute"?
fn has_flag(args: &[String], key: &str) -> bool {
    args.iter().any(|a| a == key)
}

fn print_usage() {
    println!(
        "🎴 UNO para la terminal\n\
\n\
USO:\n\
  uno server [--port P] [--seats N]      Inicia un servidor (mesa de N, por defecto 4).\n\
  uno join <host> [--port P] [--name X] [--mute]   Únete a una partida en host:P.\n\
  uno solo [--bots N] [--name X] [--mute]          Juega tú solo contra N bots (por defecto 3).\n\
\n\
  --mute  arranca sin sonido (también se silencia con la tecla m en partida).\n\
\n\
EJEMPLOS:\n\
  uno solo                 # partida rápida contra 3 bots\n\
  uno server --seats 4     # aloja una mesa de 4 en el puerto 45777\n\
  uno join 192.168.1.50    # te unes a la mesa de tu amigo\n\
\n\
Puerto por defecto: 45777 (45778 en modo solo)."
    );
}
