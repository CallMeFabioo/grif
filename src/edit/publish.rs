//! Share the recording guard and collision-safe publication across export formats.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use crate::output::TempGif;

pub(super) fn publish(
    input: &Path,
    suffix: &str,
    extension: &str,
    cancel: &AtomicBool,
    encode: impl FnOnce(&mut BufWriter<File>) -> Result<(), String>,
) -> Result<PathBuf, String> {
    let (temp, file) =
        TempGif::export(input).map_err(|e| format!("could not create temporary file: {e}"))?;
    let mut writer = BufWriter::new(file);
    encode(&mut writer)?;
    writer
        .flush()
        .and_then(|()| writer.get_ref().sync_all())
        .map_err(|e| format!("could not save export: {e}"))?;
    drop(writer);

    temp.publish_export(input, suffix, extension, cancel)
}
