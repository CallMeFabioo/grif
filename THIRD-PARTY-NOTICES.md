# Third-party notices

Grif itself is distributed under the MIT License (see `LICENSE`).

What is in the program, `grif.exe` on Windows. The installer puts the license texts in its `licenses`
folder, and `Grif.app` has them in `Contents/Resources`; they come from
`packaging/licenses` and `assets/fonts`. The exact commits are pinned in `package.lock`.

| Component | License | Source |
| --- | --- | --- |
| Blood standard library and runtime | MIT | https://github.com/anomalyco/blood |
| ui, ui.app, ui.tokens, image, semver and the packages they use | MIT | https://github.com/anomalyco/blood |
| Inter, three weights of a reduced character set | SIL Open Font License 1.1, in `Inter-LICENSE.txt` | https://github.com/rsms/inter |
| Microsoft Visual C++ runtime library (`libvcruntime`, linked in; Windows only) | Microsoft Visual Studio license, distributable code | https://visualstudio.microsoft.com/license-terms/ |

Parts of Blood's library that end up in the program derive from other work, such as Unicode data,
libdeflate and Zstandard. `Blood-THIRD-PARTY-NOTICES.md` names them and has their licenses.

The color quantizer in `src/neuquant.blood` is ported from
[color_quant](https://github.com/image-rs/color_quant) (MIT).

## Older versions

Grif 0.6.1 and earlier were written in Rust. The notices for them are in this file at the tag of each version.
