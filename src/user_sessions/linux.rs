//! Linux: the login manager's session files.

use super::Session;
use crate::fs_root::FsRoot;

pub fn current() -> Vec<Session> {
    super::read(&FsRoot::system())
}
