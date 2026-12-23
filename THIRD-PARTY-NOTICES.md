# Third-party notices

Grif itself is distributed under the MIT License (see `LICENSE`).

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
Before a public release, ship those license texts with the installer.

The color quantizer in `src/neuquant.blood` is ported from
[color_quant](https://github.com/image-rs/color_quant) (MIT).

## Older versions

Grif 0.6.1 and earlier were written in Rust. The notices for them are in this file at the tag of each version.
