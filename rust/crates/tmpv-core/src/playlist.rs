//! 播放列表纯逻辑：视频、图片、音频混排，同一套上一项/下一项。

use std::path::PathBuf;

use crate::media::{MediaKind, kind_from_path};

#[derive(Debug, Clone, PartialEq)]
pub struct PlaylistItem {
    pub path: PathBuf,
    pub kind: MediaKind,
}

impl PlaylistItem {
    pub fn new(path: PathBuf) -> Self {
        let kind = kind_from_path(&path);
        Self { path, kind }
    }

    pub fn display_name(&self) -> String {
        self.path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.path.to_string_lossy().into_owned())
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Playlist {
    items: Vec<PlaylistItem>,
    current: Option<usize>,
}

impl Playlist {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn items(&self) -> &[PlaylistItem] {
        &self.items
    }

    pub fn current_index(&self) -> Option<usize> {
        self.current
    }

    pub fn current(&self) -> Option<&PlaylistItem> {
        self.current.and_then(|i| self.items.get(i))
    }

    /// 添加并去重（同一路径不重复入列），返回新项索引（已存在则返回原索引）。
    pub fn add(&mut self, path: PathBuf) -> usize {
        if let Some(i) = self.items.iter().position(|it| it.path == path) {
            return i;
        }
        self.items.push(PlaylistItem::new(path));
        self.items.len() - 1
    }

    pub fn select(&mut self, index: usize) -> Option<&PlaylistItem> {
        if index < self.items.len() {
            self.current = Some(index);
            self.current()
        } else {
            None
        }
    }

    pub fn next_item(&mut self) -> Option<&PlaylistItem> {
        let next = match self.current {
            Some(i) if i + 1 < self.items.len() => i + 1,
            None if !self.items.is_empty() => 0,
            _ => return None,
        };
        self.select(next)
    }

    pub fn previous(&mut self) -> Option<&PlaylistItem> {
        let prev = match self.current {
            Some(i) if i > 0 => i - 1,
            _ => return None,
        };
        self.select(prev)
    }

    pub fn remove(&mut self, index: usize) {
        if index >= self.items.len() {
            return;
        }
        self.items.remove(index);
        self.current = match self.current {
            Some(c) if c > index => Some(c - 1),
            Some(c) if c == index => {
                if self.items.is_empty() {
                    None
                } else {
                    Some(index.min(self.items.len() - 1))
                }
            }
            other => other,
        };
    }

    pub fn clear(&mut self) {
        self.items.clear();
        self.current = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixed_media_same_navigation() {
        let mut list = Playlist::new();
        list.add(PathBuf::from("/m/a.mp4"));
        list.add(PathBuf::from("/m/b.jpg"));
        list.add(PathBuf::from("/m/a.mp4")); // 去重
        assert_eq!(list.items().len(), 2);
        assert_eq!(list.next_item().unwrap().kind, MediaKind::Video);
        assert_eq!(list.next_item().unwrap().kind, MediaKind::StillImage);
        assert!(list.next_item().is_none());
        assert_eq!(list.previous().unwrap().kind, MediaKind::Video);
    }

    #[test]
    fn remove_current_keeps_valid_index() {
        let mut list = Playlist::new();
        list.add(PathBuf::from("/m/a.mp4"));
        list.add(PathBuf::from("/m/b.mp4"));
        list.select(1);
        list.remove(1);
        assert_eq!(list.current_index(), Some(0));
        list.remove(0);
        assert_eq!(list.current_index(), None);
    }
}
