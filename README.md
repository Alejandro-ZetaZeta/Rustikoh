# TerminalRust

TerminalRust es una terminal de escritorio escrita en Rust. Windows, Ubuntu y Parrot OS usan el mismo núcleo Rust; Ubuntu y Parrot comparten los pasos de instalación.

## Requisitos

- Rust 1.92 o posterior (instalable con [rustup](https://rustup.rs/)).
- Windows 10 o posterior; en Linux, X11 o Wayland y una sesión gráfica.
- Linux: paquetes de desarrollo de OpenGL/X11 requeridos por `eframe`.

## Descargar e instalar

Los binarios listos para usar se publican en [GitHub Releases](https://github.com/Alejandro-ZetaZeta/Rustikoh/releases). Cada release incluye un `.exe` para Windows, un paquete `.deb` y un `.tar.gz` para Linux x86_64. El paquete Linux se construye en Ubuntu 22.04 para mantener compatibilidad con Ubuntu 22.04+ y Parrot OS. En Ubuntu o Parrot, descarga el `.deb` e instala con:

```bash
sudo apt install ./terminal-rust_VERSION_amd64.deb
```

El paquete añade el lanzador al menú de aplicaciones. Para Windows, descarga y ejecuta `terminal-rust-windows-x86_64.exe`. No necesitas Rust ni clonar el repositorio para instalar una release.

El actualizador integrado consulta GitHub Releases y verifica SHA-256 antes de ofrecer una versión nueva. En Windows y para instalaciones manuales dentro de tu directorio personal en Linux puede reemplazar el binario. Para actualizar una instalación `.deb`, descarga el paquete nuevo desde Releases e instálalo:

```bash
sudo apt install ./terminal-rust_VERSION_amd64.deb
```

Como alternativa al `.deb`, extrae el `.tar.gz` y copia el ejecutable a `~/.local/bin`:

```bash
tar -xzf terminal-rust-VERSION-linux-x86_64.tar.gz
install -Dm755 terminal-rust-VERSION-linux-x86_64/terminal-rust "$HOME/.local/bin/terminal-rust"
```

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

## Publicar una release

Al subir un tag `vX.Y.Z` que coincida con la versión de `Cargo.toml`, GitHub Actions compila Windows y Linux, empaqueta los archivos y crea una release automáticamente. También se puede volver a publicar un tag existente desde **Actions → Release → Run workflow**. `Cargo.lock` se conserva para builds reproducibles y `target/` está excluido por `.gitignore`.
