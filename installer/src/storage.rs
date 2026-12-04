use std::path::Path;

use isideload::util::{fs_storage::FsStorage, storage::SideloadingStorage};

use crate::error::{Failure, Result};

pub fn open(dir: &Path) -> Result<Box<dyn SideloadingStorage>> {
    create_private_dir(dir)?;
    Ok(Box::new(FsStorage::new(dir.to_path_buf())))
}

#[cfg(unix)]
fn create_private_dir(dir: &Path) -> Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};

    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .and_then(|()| std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)))
        .map_err(|e| failure(dir, &e))
}

#[cfg(not(unix))]
fn create_private_dir(dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir).map_err(|e| failure(dir, &e))
}

fn failure(dir: &Path, e: &std::io::Error) -> Failure {
    Failure::new(format!(
        "cannot create the folder {} where the installer keeps its signing key ({e}). Make it writable, then rerun",
        dir.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_stored_is_read_back_by_a_new_handle_so_a_rerun_reuses_it() {
        let base = tempfile::tempdir().unwrap();
        let dir = base.path().join("sidestore-installer");
        open(&dir).unwrap().store_data("hash/key", b"secret key bytes").unwrap();
        let again = open(&dir).unwrap();
        assert_eq!(again.retrieve_data("hash/key").unwrap(), Some(b"secret key bytes".to_vec()));
        assert_eq!(again.retrieve_data("missing").unwrap(), None);
    }

    #[cfg(unix)]
    #[test]
    fn the_folder_is_private_to_the_user_even_when_it_already_existed_looser() {
        use std::os::unix::fs::PermissionsExt;

        let base = tempfile::tempdir().unwrap();
        let dir = base.path().join("sidestore-installer");
        std::fs::create_dir(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        open(&dir).unwrap();
        assert_eq!(std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
    }
}
