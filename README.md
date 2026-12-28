# Phoenix Packer for Linux

A portable Discord Phoenix installer for 64-bit Linux, written in Rust. It's a single executable that installs everything in your home folder, without root.

![Phoenix Packer window](docs/screenshot.png)

Looking for the Windows version? It's in [PhoenixPacker](https://github.com/morlockx/PhoenixPacker).

> This is a modified client and is not affiliated with Discord. Modified clients go against Discord's Terms of Service, so use it at your own risk.

## Install

Download `phoenix-packer-linux-x86_64.tar.gz` from the [latest release](../../releases/latest), then open a terminal in your downloads folder:

```sh
tar xzf phoenix-packer-linux-x86_64.tar.gz
./phoenix-packer
```

Choose your options and click **Inject**. Run the same program again to update or uninstall Discord Phoenix.

You need an x86_64 computer and glibc 2.28 or newer (Ubuntu 20.04, Debian 10, Fedora 29 and later). ARM is not supported.

If the window doesn't open or stays black, which can happen in virtual machines, try software rendering:

```sh
LIBGL_ALWAYS_SOFTWARE=1 ./phoenix-packer
```

## What it does

1. Downloads the latest build from Discord's servers and verifies its SHA-256.
2. Patches the executable: removes the access gate, disables the local build expiry and, if you want, enables Experiments.
3. Installs it to `~/.local/share/discordphoenix`.
4. Adds it to the applications menu and the desktop, and pins it to the dock on GNOME.

If the download fails or you cancel it, your current installation stays as it was.

## Build from source

If you'd rather not trust the binary, build it yourself. You need a C compiler and [Rust](https://rustup.rs) 1.95 or newer.

| Distribution | C compiler |
| --- | --- |
| Debian, Ubuntu, Mint | `sudo apt install build-essential` |
| Fedora | `sudo dnf install gcc` |
| Arch, Manjaro | `sudo pacman -S base-devel` |

```sh
git clone https://github.com/morlockx/PhoenixPackerLinux
cd PhoenixPackerLinux
cargo build --release
./target/release/phoenix-packer
```

To run the tests:

```sh
cargo test
```

## Code overview

| File | Contents |
| --- | --- |
| `src/main.rs` | Entry point |
| `src/app.rs` | Window (egui) |
| `src/installer.rs` | Install, update and uninstall |
| `src/download.rs` | Download, resume and SHA-256 check |
| `src/unpack.rs` | Package extraction (tar + Brotli) |
| `src/desktop.rs` | Menu entry, desktop shortcut and dock |
| `src/patch/elf.rs` | Linux executable parser |
| `src/patch/access.rs` | Phoenix access patch |
| `src/patch/expiry.rs` | Build expiry patch |
| `src/patch/experiments.rs` | Experiments patch |
| `tests/` | Checks the patches against the original patcher's output |

## If it stops working

The patch finds the access gates by name, and the `EXPERIMENTS` list in `src/patch/access.rs` runs until March 2027. If Discord changes them, check what was updated in DiscordPhoenixPatcher and port the changes.

## Credits

The patches are ported from [DiscordPhoenixPatcher](https://github.com/Vendicated/DiscordPhoenixPatcher) by Vendicated.
