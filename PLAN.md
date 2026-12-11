# Grif roadmap

Grif records one region on one Windows monitor and saves a GIF locally. The first recording
workflow and Windows distribution are complete. See the [changelog](CHANGELOG.md) for individual
releases and [technical findings](FINDINGS.md#14-decision-status) for evidence and open questions.

## Shipped

| Milestone | What works |
| --- | --- |
| Selection | A global shortcut opens the selector on the pointer's monitor. Drag to start or press Esc to cancel. |
| Recording | Windows Graphics Capture supplies cropped frames. A click-through outline and timer show the recording area and let you stop. |
| GIF output | The encoder preserves pauses, limits queued memory and publishes a unique file after finalization. |
| Preview and sharing | The result window plays the GIF, shows its dimensions, duration and size, and lets you copy, open or locate the file. |
| Settings | Users can change the shortcut, frame rate, cursor capture, duration and folder, start Grif at sign-in and control update checks. |
| Distribution | Per-user x64 setup, About window and public GitHub Releases with Ed25519-signed update manifests. |
| Validation | Windows CI runs Rust checks, Tear models and a release build. The local native suite exercises the desktop from shortcut to decoded GIF. |

## Validation still needed

- On the next release, upgrade a previous GitHub-enabled installation directly from the public
  feed. Confirm the offer, download, installation, relaunch and preserved settings.
- Exercise display scales of 125%, 150% and 200%, mixed DPI and a secondary display with a negative
  origin. Record results separately from simulated geometry tests.
- Test Windows 10 x64 starting at version 2004 before claiming support. Check the system capture
  border as well as Grif's own controls.

## Possible improvements

These are open proposals with no assigned release.

- Sign the installer and executable with Authenticode.
- Compare file size and visual quality on gradients and antialiased text before changing palette
  selection, dithering or changed-region encoding.
- Explore showing a selector on each display while still recording one region on one monitor.

See [Testing](docs/testing.md) for acceptance criteria and [Releasing](docs/releasing.md)
for the steps to publish a candidate.
