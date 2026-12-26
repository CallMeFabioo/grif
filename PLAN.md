# Grif roadmap

Grif records one region on one Windows monitor and saves a GIF locally. The first recording
workflow and Windows distribution are complete. See the [changelog](CHANGELOG.md) for individual
releases and [technical findings](FINDINGS.md#14-decision-status) for evidence and open questions.

## Shipped

| Milestone | What works |
| --- | --- |
| Selection | Drag or select a window on any display, move an area between displays, adjust a crop in physical pixels, mask private areas and save favorite regions. |
| Recording | A countdown, pause and resume, input highlights and an optional 10, 20 or 30 second replay share one capture session. |
| GIF output | The encoder preserves pauses, limits queued memory and publishes a unique file after finalization. |
| Preview and sharing | Preview, drag, copy, rename, recycle and reopen recent GIFs. Record the last area again with its masks. |
| Editing | Trim, retime, repeat, shorten holds, freeze the last frame, export PNGs and fit a GIF to a size limit. |
| Settings | Save recording and demo profiles, choose a clipboard policy and configure system integration. |
| Distribution | Per-user x64 setup, About window and public GitHub Releases with Ed25519-signed update manifests. |
| Validation | Windows CI runs the checks, builds the installer and starts the program. The desktop tests exercise Grif from shortcut to decoded GIF. |

## Validation still needed

- On the next release, upgrade a previous GitHub-enabled installation directly from the public
  feed. Confirm the offer, download, installation, relaunch and preserved settings.
- Exercise display scales of 125%, 150% and 200%, mixed DPI and a secondary display with a negative
  origin. Include dragging an area between displays and sending it with Tab. Record results separately
  from simulated geometry tests.
- Test Windows 10 x64 starting at version 2004 before claiming support. Check the system capture
  border as well as Grif's own controls.

## Possible improvements

These are open proposals with no assigned release.

- Sign the installer and executable with Authenticode.
- Evaluate dithering against the current changed-region encoder on additional motion-heavy captures.

See [Testing](docs/testing.md) for acceptance criteria and [Releasing](docs/releasing.md)
for the steps to publish a candidate.
