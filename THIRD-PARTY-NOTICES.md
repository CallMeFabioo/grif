# Third-party notices

Grif itself is distributed under the MIT License (see `LICENSE`). It depends on the following
components, whose licenses are reproduced in their source distributions:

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
