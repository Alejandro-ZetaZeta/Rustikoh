# TerminalRust

TerminalRust es una terminal de escritorio escrita en Rust. Windows, Ubuntu y Parrot OS usan el mismo núcleo Rust; Ubuntu y Parrot comparten los pasos de instalación.

## Requisitos

- Rust 1.92 o posterior (instalable con [rustup](https://rustup.rs/)).
- Windows 10 o posterior; en Linux, X11 o Wayland y una sesión gráfica.
- Linux: paquetes de desarrollo de OpenGL/X11 requeridos por `eframe`.

## Ejecutar desde el código

### Windows (PowerShell)

```powershell
cargo run --release
```

### Ubuntu y Parrot OS

```bash
sudo apt update
sudo apt install build-essential pkg-config libx11-dev libxkbcommon-dev libwayland-dev libgl1-mesa-dev
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
source "$HOME/.cargo/env"
cargo run --release
```

En Parrot, basado en Debian, se usan los mismos paquetes `apt`. Si ya tienes Rust instalado, omite la instalación con `rustup`.

## Compilar

```bash
cargo build --release
```

El ejecutable queda en `target/release/terminal-rust.exe` en Windows y `target/release/terminal-rust` en Linux. En Windows, `powershell -ExecutionPolicy Bypass -File scripts\release.ps1` instala el ejecutable en el perfil del usuario.

En Ubuntu o Parrot puedes instalar el binario compilado para tu usuario y abrirlo desde el terminal:

```bash
mkdir -p "$HOME/.local/bin"
install -Dm755 target/release/terminal-rust "$HOME/.local/bin/terminal-rust"
```

Agrega `"$HOME/.local/bin"` a `PATH` si aún no está incluido. No hay diferencias entre Ubuntu y Parrot para estos pasos.

## Estado de portabilidad

La terminal integrada, los perfiles Bash/Zsh/Fish y el inicio automático XDG funcionan en Linux. El listado de procesos/puertos, la protección de procesos descendientes y la actualización dentro de la aplicación siguen siendo específicos de Windows por ahora.

## GitHub

Clona el repositorio y ejecuta los comandos de compilación de tu sistema. No subas `target/`: está excluido por `.gitignore`. `Cargo.lock` se conserva para builds reproducibles.
