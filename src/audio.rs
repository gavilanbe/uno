//! Audio sin dependencias: reproduce los WAV de `assets/audio` con `afplay`
//! (incluido en macOS). Los efectos son "dispara y olvida"; la música de fondo
//! corre en un hilo que la repite en bucle y se puede cambiar o silenciar.
//!
//! Si no hay `afplay` o no se encuentran los assets, todo se vuelve no-op: el
//! juego funciona igual, sin sonido.

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

#[derive(Clone)]
pub struct Audio {
    inner: Arc<Inner>,
}

struct Inner {
    enabled: AtomicBool,
    dir: Option<PathBuf>,
    bgm: Mutex<Bgm>,
}

#[derive(Default)]
struct Bgm {
    gen: u64,
    pid: Option<u32>,
    current: Option<String>,
}

impl Audio {
    /// Construye el motor. `on` indica si arranca con sonido activado.
    pub fn new(on: bool) -> Audio {
        let has_player = std::path::Path::new("/usr/bin/afplay").exists();
        let dir = if has_player { find_assets() } else { None };
        Audio {
            inner: Arc::new(Inner {
                enabled: AtomicBool::new(on && dir.is_some()),
                dir,
                bgm: Mutex::new(Bgm::default()),
            }),
        }
    }

    /// ¿Hay sonido disponible y activado?
    pub fn is_on(&self) -> bool {
        self.inner.enabled.load(Ordering::Relaxed)
    }

    /// ¿Hay assets cargados (haya sonido o no)?
    pub fn available(&self) -> bool {
        self.inner.dir.is_some()
    }

    /// Activa o silencia. Al silenciar, corta la música. Devuelve el estado nuevo.
    pub fn toggle(&self) -> bool {
        let now = !self.is_on() && self.available();
        self.inner.enabled.store(now, Ordering::Relaxed);
        if !now {
            self.stop_bgm();
        }
        now
    }

    /// Reproduce un efecto (nombre de archivo en assets/audio), sin bloquear.
    pub fn sfx(&self, name: &str) {
        if !self.is_on() {
            return;
        }
        let path = match &self.inner.dir {
            Some(d) => d.join(name),
            None => return,
        };
        if let Ok(mut child) = spawn_afplay(&path) {
            // Hilo breve que recoge el proceso para no dejar zombis.
            thread::spawn(move || {
                let _ = child.wait();
            });
        }
    }

    /// Pone música de fondo. Si `looping`, se repite hasta cambiar/parar.
    /// Llamar con el mismo track en bucle no lo reinicia.
    pub fn play_bgm(&self, name: &str, looping: bool) {
        if !self.is_on() {
            return;
        }
        let path = match &self.inner.dir {
            Some(d) => d.join(name),
            None => return,
        };
        let mut bgm = self.inner.bgm.lock().unwrap();
        if looping && bgm.current.as_deref() == Some(name) {
            return; // ya está sonando este tema
        }
        bgm.gen += 1;
        let g = bgm.gen;
        let old = bgm.pid.take();
        bgm.current = if looping { Some(name.to_string()) } else { None };
        drop(bgm);

        if let Some(pid) = old {
            kill_pid(pid);
        }
        let inner = Arc::clone(&self.inner);
        thread::spawn(move || bgm_loop(inner, g, path, looping));
    }

    /// Detiene la música de fondo.
    pub fn stop_bgm(&self) {
        let mut bgm = self.inner.bgm.lock().unwrap();
        bgm.gen += 1;
        bgm.current = None;
        let old = bgm.pid.take();
        drop(bgm);
        if let Some(pid) = old {
            kill_pid(pid);
        }
    }
}

/// Bucle de un track: lo reproduce y, si toca, lo repite mientras nadie cambie
/// la "generación" (es decir, mientras no se ponga otro tema ni se pare).
fn bgm_loop(inner: Arc<Inner>, g: u64, path: PathBuf, looping: bool) {
    loop {
        let mut child = match spawn_afplay(&path) {
            Ok(c) => c,
            Err(_) => return,
        };
        {
            let mut bgm = inner.bgm.lock().unwrap();
            if bgm.gen != g {
                drop(bgm);
                let _ = child.kill();
                let _ = child.wait();
                return;
            }
            bgm.pid = Some(child.id());
        }
        let _ = child.wait();

        let bgm = inner.bgm.lock().unwrap();
        if bgm.gen != g {
            return; // alguien cambió de tema o paró
        }
        drop(bgm);

        if !looping || !inner.enabled.load(Ordering::Relaxed) {
            let mut bgm = inner.bgm.lock().unwrap();
            if bgm.gen == g {
                bgm.pid = None;
            }
            return;
        }
    }
}

fn spawn_afplay(path: &std::path::Path) -> std::io::Result<std::process::Child> {
    Command::new("/usr/bin/afplay")
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
}

fn kill_pid(pid: u32) {
    let _ = Command::new("kill")
        .arg(pid.to_string())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// Busca el directorio de assets junto al CWD o al ejecutable.
fn find_assets() -> Option<PathBuf> {
    let mut candidates = vec![PathBuf::from("assets/audio")];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(d) = exe.parent() {
            candidates.push(d.join("assets/audio"));
            candidates.push(d.join("../../assets/audio"));
        }
    }
    candidates.into_iter().find(|p| p.is_dir())
}

/// Elige UN efecto representativo para un lote de líneas de registro.
/// Devuelve `None` para chat o líneas sin sonido asociado.
pub fn sfx_for_log(lines: &[String]) -> Option<&'static str> {
    let joined = lines.join(" ").to_lowercase();
    if joined.contains('💬') {
        return None;
    }
    if joined.contains("pilla") || joined.contains("olvidó") {
        Some("sfx_catch.wav")
    } else if joined.contains("canta uno") || joined.contains("dice uno") {
        Some("sfx_uno.wav")
    } else if joined.contains("comodín") || joined.contains("color cambiado") || joined.contains("color:") {
        Some("sfx_wild.wav")
    } else if joined.contains("skip")
        || joined.contains("reverse")
        || joined.contains("+2")
        || joined.contains("+4")
        || joined.contains("pierde el turno")
        || joined.contains("sentido")
    {
        Some("sfx_action.wav")
    } else if joined.contains("juega") {
        Some("sfx_play.wav")
    } else if joined.contains("roba") {
        Some("sfx_draw.wav")
    } else {
        None
    }
}
