//! 播放列表纯逻辑：视频、图片、音频混排，同一套上一项/下一项。

use std::path::{Path, PathBuf};

use crate::media::{MediaKind, kind_from_path};

#[derive(Debug, Clone, PartialEq)]
pub struct PlaylistItem {
    pub path: PathBuf,
    pub kind: MediaKind,
    /// 时长（秒），事件回灌后才有；未知为 None（列表先显示文件名）。
    pub duration: Option<f64>,
}

impl PlaylistItem {
    pub fn new(path: PathBuf) -> Self {
        let kind = kind_from_path(&path);
        Self {
            path,
            kind,
            duration: None,
        }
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

    /// 批量添加并去重（添加文件多选/打开文件夹同一路径），
    /// 返回每条输入对应的索引（已存在返回原索引），不改变当前项。
    pub fn add_many(&mut self, paths: Vec<PathBuf>) -> Vec<usize> {
        paths.into_iter().map(|path| self.add(path)).collect()
    }

    /// 回填某路径的时长（播放事件探到后调用）；路径不在列表或
    /// 秒数非法（负/非有限）返回 false，不写脏数据。
    pub fn set_duration(&mut self, path: &Path, seconds: f64) -> bool {
        if !seconds.is_finite() || seconds < 0.0 {
            return false;
        }
        if let Some(item) = self.items.iter_mut().find(|it| it.path == path) {
            item.duration = Some(seconds);
            true
        } else {
            false
        }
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
    fn add_many_dedup_and_duration_20_times() {
        // 连测20次+影响面：重复批量添加不增长、不改当前项，
        // 时长回填幂等，其他项时长不受影响。
        let mut list = Playlist::new();
        let paths = vec![
            PathBuf::from("/m/a.mp4"),
            PathBuf::from("/m/b.jpg"),
            PathBuf::from("/m/a.mp4"),
        ];
        for _ in 0..20 {
            let indices = list.add_many(paths.clone());
            assert_eq!(indices, vec![0, 1, 0]);
            assert_eq!(list.items().len(), 2);
            assert_eq!(list.current_index(), None);
            assert!(list.set_duration(Path::new("/m/a.mp4"), 60.0));
            assert_eq!(list.items()[0].duration, Some(60.0));
            assert_eq!(list.items()[1].duration, None);
        }
        assert!(!list.set_duration(Path::new("/m/nope.mp4"), 1.0));
        assert!(!list.set_duration(Path::new("/m/a.mp4"), -1.0));
        assert!(!list.set_duration(Path::new("/m/a.mp4"), f64::NAN));
        assert_eq!(list.items()[0].duration, Some(60.0));
    }

    #[test]
    fn clear_and_remove_20_times_idempotent() {
        let mut list = Playlist::new();
        list.add_many(vec![PathBuf::from("/m/a.mp4"), PathBuf::from("/m/b.mp4")]);
        list.select(0);
        for _ in 0..20 {
            list.remove(99); // 越界删除幂等无操作
            assert_eq!(list.items().len(), 2);
            assert_eq!(list.current_index(), Some(0));
        }
        for _ in 0..20 {
            list.clear();
            assert!(list.items().is_empty());
            assert_eq!(list.current_index(), None);
        }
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
