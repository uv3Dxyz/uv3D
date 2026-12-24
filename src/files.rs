use std::{
    fs::File,
    io::{BufWriter, Write},
    path::Path,
};

// Keep the previous file intact until the complete replacement is on disk.
pub fn write_file<E: std::fmt::Display>(
    path: &Path,
    serialize: impl FnOnce(&mut BufWriter<&mut File>) -> Result<(), E>,
) -> Result<(), String> {
    write_binary(path, |w| {
        serialize(w).map_err(|e| e.to_string())?;
        w.write_all(b"\n").map_err(|e| e.to_string())
    })
}

pub fn write_binary<E: std::fmt::Display>(
    path: &Path,
    serialize: impl FnOnce(&mut BufWriter<&mut File>) -> Result<(), E>,
) -> Result<(), String> {
    let parent = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    {
        let mut writer = BufWriter::with_capacity(128 * 1024, temp.as_file_mut());
        serialize(&mut writer).map_err(|e| e.to_string())?;
        writer.flush().map_err(|e| e.to_string())?;
    }
    temp.as_file().sync_all().map_err(|e| e.to_string())?;
    temp.persist(path).map_err(|e| e.error.to_string())?;
    Ok(())
}
