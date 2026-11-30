# Ferrocraft

Ferrocraft is a Minecraft 1.8.9 client written in Rust. It joins vanilla 1.8.9 servers (protocol 47) in offline mode and in online mode.
It draws the world with wgpu and runs original Forge 1.8.9 mods through a Java 8 mod host.
Each part of the game is ported method by method from the vanilla client and tested against the real 1.8.9 client classes.
The goal is vanilla behavior on PvP servers.
Ferrocraft is in development. It is not affiliated with Mojang or Microsoft, and it needs your own copy of the vanilla 1.8.9 client jar.

![Ferrocraft 1.8.9 client in a local offline server: terrain, water, hotbar and held item](docs/media/screenshot.png)

## Requirements

- To install a release: a Microsoft account that owns Minecraft: Java Edition. See [docs/install.md](docs/install.md).
- To build from source (verified on Linux x86_64):
  - Rust 1.100.0. The file `rust-toolchain.toml` selects it when you use [rustup](https://rustup.rs).
  - A C compiler and `pkg-config`, the ALSA development files (`libasound2-dev`), and Vulkan (a GPU driver, or `mesa-vulkan-drivers` for software drawing).
  - Java 8 or newer (`java` and `javac`) for the local test server and the tests. Java 17 is tested.
  - `curl`. The run script downloads the vanilla 1.8.9 client jar from Mojang.

## Install, build and run

Install a release (no Rust toolchain needed). Close OneClient first.

    curl -fsSL https://github.com/i098/ferrocraft/releases/latest/download/install.sh | sh

On Windows, use PowerShell:

    irm https://github.com/i098/ferrocraft/releases/latest/download/install.ps1 | iex

Uninstall with `~/.ferrocraft/ferrocraft-launcher uninstall`.
For the steps that follow the installer, launcher setups, uninstall details and the mod folders, read [docs/install.md](docs/install.md).
Put Forge 1.8.9 mods in `mods/` or `mods/1.8.9/` under the installation's game directory. Press F8 in the game to reload them.

Build from source and join a local offline server. Run the commands from the root of the repository, in two terminals. A clean build takes about 2 minutes on a fast machine.

    cargo build --release -p ferrocraft-engine
    harness/testserver/run.sh

The server prints a log line that contains `Done (` when it is ready. The first start also prints some `FileNotFoundException` stack traces for missing JSON files. They are normal. In the second terminal, run:

    harness/client/run.sh --width 1280 --height 720

The script downloads the client jar to `$TMPDIR/ferrocraft-game` (checks its SHA-1) and starts the engine on `127.0.0.1:25565`.
The server console prints a log line that contains `Player joined the game` when the client joins. The client prints only `no sound: assets index or output device not found`, which is normal without the launcher assets. Set `FC_PORT` in both terminals to use a port other than 25565. For a machine with no desktop, the other options and the tests, see [CONTRIBUTING.md](CONTRIBUTING.md).

## Status and parity

The target is Minecraft 1.8.9 only. Minecraft 1.7.10 is not supported and is not scheduled (scope decision of 2026-11-07).
Every row compares Ferrocraft with the vanilla 1.8.9 client. A row is `Works` (with a source), `Partial` (with the open issues), or `Not yet`.
Each `Partial` link is a live GitHub search on issue titles, so it does not go stale. It is a keyword match and can list an unrelated issue.

| Area | Status | Source |
| --- | --- | --- |
| Network protocol 1.8.9 (version 47): handshake, login, play, compression, encryption | Works | [`crates/protocol/tests/roundtrip.rs`](crates/protocol/tests/roundtrip.rs), CI job `check` |
| Join a server in offline mode | Works | [`crates/net-client/tests/server.rs`](crates/net-client/tests/server.rs), run against [`harness/testserver`](harness/testserver/README.md) |
| Join a server in online mode (Mojang session, encryption) | Works | `online_mode_login_joins_the_local_server`, see [`harness/testserver/README.md`](harness/testserver/README.md) |
| Player movement and physics | Works | Differential tests against the real 1.8.9 client classes ([`crates/world/README.md`](crates/world/README.md)), CI job `check` |
| Break and place blocks | Works | [`crates/engine/tests/place_server.rs`](crates/engine/tests/place_server.rs) and the break-speed tests in `crates/world` |
| Blocks, block models and terrain | [Partial: open issues](https://github.com/i098/ferrocraft/issues?q=is%3Aissue+is%3Aopen+in%3Atitle+%28block+OR+model+OR+terrain%29) | [`crates/render/README.md`](crates/render/README.md) |
| Sky, clouds, light and fog | [Partial: open issues](https://github.com/i098/ferrocraft/issues?q=is%3Aissue+is%3Aopen+in%3Atitle+%28sky+OR+cloud+OR+light+OR+fog+OR+dark+OR+underside%29) | [`crates/render/README.md`](crates/render/README.md) |
| Mobs, dropped items and item frames | [Partial: open issues](https://github.com/i098/ferrocraft/issues?q=is%3Aissue+is%3Aopen+in%3Atitle+%28mob+OR+item+OR+frame+OR+skull+OR+head%29) | [`crates/render/README.md`](crates/render/README.md) |
| Held items and first-person view | [Partial: open issues](https://github.com/i098/ferrocraft/issues?q=is%3Aissue+is%3Aopen+in%3Atitle+%28first-person+OR+held+OR+overlay%29) | [`crates/render/README.md`](crates/render/README.md) |
| Player skins and capes | [Partial: open issues](https://github.com/i098/ferrocraft/issues?q=is%3Aissue+is%3Aopen+in%3Atitle+%28skin+OR+cape+OR+Alex+OR+Steve%29) | [`crates/engine/README.md`](crates/engine/README.md) |
| Particles | [Partial: open issues](https://github.com/i098/ferrocraft/issues?q=is%3Aissue+is%3Aopen+in%3Atitle+%28particle+OR+explosion+OR+puffs+OR+specks%29) | [`crates/render/README.md`](crates/render/README.md) |
| HUD and F3 screen | [Partial: open issues](https://github.com/i098/ferrocraft/issues?q=is%3Aissue+is%3Aopen+in%3Atitle+%28HUD+OR+F3+OR+boss%29) | [`crates/gui/README.md`](crates/gui/README.md) |
| Inventory and other screens | [Partial: open issues](https://github.com/i098/ferrocraft/issues?q=is%3Aissue+is%3Aopen+in%3Atitle+%28inventory+OR+screen+OR+GUI%29) | [`crates/gui/README.md`](crates/gui/README.md) |
| Keyboard, mouse and window | [Partial: open issues](https://github.com/i098/ferrocraft/issues?q=is%3Aissue+is%3Aopen+in%3Atitle+%28keyboard+OR+mouse+OR+window+OR+input%29) | [`crates/input-audio/README.md`](crates/input-audio/README.md) |
| Sound | [Partial: open issues](https://github.com/i098/ferrocraft/issues?q=is%3Aissue+is%3Aopen+in%3Atitle+%28sound+OR+audio%29) | [`crates/input-audio/README.md`](crates/input-audio/README.md) |
| Forge mod host | [Partial: open issues](https://github.com/i098/ferrocraft/issues?q=is%3Aissue+is%3Aopen+in%3Atitle+%28modhost+OR+Forge+OR+mod%29) | [Mod host](docs/mod-host.md) |
| Installer | [Partial: open issues](https://github.com/i098/ferrocraft/issues?q=is%3Aissue+is%3Aopen+in%3Atitle+%28installer+OR+launcher%29) | [`crates/launcher/README.md`](crates/launcher/README.md) |
| Minecraft 1.7.10 client, protocol and mods | Not yet: not supported and not scheduled | Scope decision of 2026-11-07 |

## Roadmap

Open epics:

- [#540](https://github.com/i098/ferrocraft/issues/540): full vanilla-parity play test in the windowed client.
- [#545](https://github.com/i098/ferrocraft/issues/545): placement audit of every particle effect and every made or ported texture against vanilla.

Next steps:

- Fix the open parity issues in the table above, one issue for each change. A maintainer closes an issue only after a test in the live client against vanilla 1.8.9.
- Make the installer work for a new user with no launcher: [#830](https://github.com/i098/ferrocraft/issues/830) and [#831](https://github.com/i098/ferrocraft/issues/831).
- Keep Forge HUD mods in step with the game state: [#871](https://github.com/i098/ferrocraft/issues/871).
- Remove the slow-CI failure in the mod host tests: [#917](https://github.com/i098/ferrocraft/issues/917).

All open issues: [github.com/i098/ferrocraft/issues](https://github.com/i098/ferrocraft/issues).

## Documentation

- [Install](docs/install.md)
- [Architecture](docs/architecture.md)
- [Workspace layout](docs/layout.md)
- [Mod host](docs/mod-host.md)
- [Third-party credits and notices](THIRD_PARTY.md)

## Contributing

Read [CONTRIBUTING.md](CONTRIBUTING.md) before you open an issue or a pull request.

## Credits

Thanks to [Polyfrost](https://polyfrost.org/projects/oneclient/) and the OneLauncher contributors for OneClient.
Thanks to the [Ornithe](https://ornithemc.net/) and [Fabric](https://fabricmc.net/) contributors for the mod platform.

## License

Ferrocraft is licensed under the [MIT License](LICENSE). Minecraft is a trademark of Mojang AB. The vanilla client jar is not part of this repository.
