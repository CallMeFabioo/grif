# Third-party notices

Grif itself is distributed under the MIT License (see `LICENSE`).

## Blood version

Everything built by `scripts/package-windows.ps1`. The exact commits are pinned in `package.lock`.

| Component | License | Source |
| --- | --- | --- |
| Blood standard library and runtime | MIT | https://github.com/anomalyco/blood |
| ui, ui.app, ui.tokens, image, semver and the packages they use | MIT | https://github.com/anomalyco/blood |
| Inter, three weights of a reduced character set | SIL Open Font License 1.1, in `Inter-LICENSE.txt` | https://github.com/rsms/inter |
| Microsoft Visual C++ runtime library (`libvcruntime`, linked in) | Microsoft Visual Studio license, distributable code | https://visualstudio.microsoft.com/license-terms/ |

Parts of Blood's library that end up in `grif.exe` derive from other work, such as Unicode data,
libdeflate and Zstandard. Blood's
[third-party notices](https://github.com/anomalyco/blood/blob/HEAD/THIRD-PARTY-NOTICES.md) name them.
Before a public release of this version, ship those license texts with the installer.

The color quantizer in `src/neuquant.blood` is ported from color_quant (MIT), listed below.

## Rust version

It depends on the following components, whose licenses are reproduced in their source distributions:

| Component | License | Source |
| --- | --- | --- |
| Rune, rune-kit, rune-theme-opencode | MIT | https://github.com/anomalyco/rune |
| Inter | SIL Open Font License 1.1 | https://github.com/rsms/inter |
| IBM Plex Mono | SIL Open Font License 1.1 | https://github.com/IBM/plex |
| gif | MIT OR Apache-2.0 | https://github.com/image-rs/image-gif |
| color_quant | MIT | https://github.com/image-rs/color_quant |
| windows-capture | MIT | https://github.com/NiiightmareXD/windows-capture |
| rfd (folder dialog, through Rune) | MIT | https://github.com/PolyMeilex/rfd |
| windows | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| serde, serde_json | MIT OR Apache-2.0 | https://serde.rs |
| semver | MIT OR Apache-2.0 | https://github.com/dtolnay/semver |
| sha2 | MIT OR Apache-2.0 | https://github.com/RustCrypto/hashes |
| ed25519-compact | MIT | https://github.com/jedisct1/rust-ed25519-compact |
| png | MIT OR Apache-2.0 | https://github.com/image-rs/image-png |
| tear-host, tear-protocol, tear-pbt, tear-pbt-core, tear-pbt-macros (tests) | MIT | https://github.com/anomalyco/tear |

The complete transitive dependency set is pinned in `Cargo.lock`. Their license texts are in
the crate sources in the Cargo registry. Before a public binary release, generate a complete
notices file from `Cargo.lock` (for example with `cargo about`) and ship it with the installer.
