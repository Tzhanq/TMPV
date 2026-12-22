//! 进度条缩略图预览：后台线程调 player `thumbnail_at`（第二
//! libmpv 实例，同步阻塞），结果经通道回 UI 线程；缓存有界。
//!
//! 纪律：
//! - 同一时刻最多一个在途请求；悬停快速移动只保留最新目标，
//!   旧目标不排队（不让后台线程追赶已过时的位置）。
//! - 缓存键 = (路径, 秒数取整到 2 秒档)，上限固定条数，
//!   超出淘汰最旧；失败也缓存（同一位置不反复重试卡顿），
//!   失败只显示时间、不放假图。
//! - 线程只做 thumbnail_at，不碰 UI 状态。

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};

/// 缓存上限（条）。每条一张 ≤320×320 PNG，有界不无限长。
const CACHE_LIMIT: usize = 48;
/// 秒数分档：2 秒一档，悬停微移不重复生成。
const BUCKET_SECONDS: f64 = 2.0;

type Key = (PathBuf, i64);

fn key_for(path: &Path, seconds: f64) -> Key {
    let bucket = (seconds.max(0.0) / BUCKET_SECONDS).floor() as i64;
    (path.to_path_buf(), bucket)
}

pub struct ThumbnailCache {
    /// (键, PNG 字节；None = 生成失败，已如实记录不重试)
    entries: VecDeque<(Key, Option<Vec<u8>>)>,
    in_flight: Option<Key>,
    /// 在途期间的最新待请求目标（只留一个，旧的丢弃）。
    pending: Option<(PathBuf, f64)>,
    tx: Sender<(Key, Option<Vec<u8>>)>,
    rx: Receiver<(Key, Option<Vec<u8>>)>,
}

impl Default for ThumbnailCache {
    fn default() -> Self {
        Self::new()
    }
}

impl ThumbnailCache {
    pub fn new() -> Self {
        let (tx, rx) = channel();
        Self {
            entries: VecDeque::new(),
            in_flight: None,
            pending: None,
            tx,
            rx,
        }
    }

    /// 查缓存：Some(Some(png)) 有图；Some(None) 已知失败；
    /// None 尚未生成（调用方应 request）。
    pub fn get(&self, path: &Path, seconds: f64) -> Option<Option<&[u8]>> {
        let key = key_for(path, seconds);
        self.entries
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| v.as_deref())
    }

    /// 请求生成（已缓存/已在途同目标则不重复发）。
    pub fn request(&mut self, path: PathBuf, seconds: f64) {
        let key = key_for(&path, seconds);
        if self.entries.iter().any(|(k, _)| *k == key) {
            return;
        }
        if self.in_flight.as_ref() == Some(&key) {
            return;
        }
        if self.in_flight.is_some() {
            // 只保留最新目标，旧目标不排队。
            self.pending = Some((path, seconds));
            return;
        }
        self.spawn(path, seconds, key);
    }

    fn spawn(&mut self, path: PathBuf, seconds: f64, key: Key) {
        self.in_flight = Some(key.clone());
        let tx = self.tx.clone();
        let thread_key = key.clone();
        let spawned = std::thread::Builder::new()
            .name("tmpv-thumbnail".into())
            .spawn(move || {
                let result = tmpv_player::Player::thumbnail_at(&path, seconds).ok();
                let _ = tx.send((thread_key, result));
            });
        if spawned.is_err() {
            // 线程起不来：记为失败，不假装有图、不反复重试。
            self.in_flight = None;
            self.insert(key, None);
        }
    }

    fn insert(&mut self, key: Key, value: Option<Vec<u8>>) {
        self.entries.retain(|(k, _)| *k != key);
        self.entries.push_back((key, value));
        while self.entries.len() > CACHE_LIMIT {
            self.entries.pop_front();
        }
    }

    /// UI 线程轮询收取结果；有新结果返回 true（需重绘）。
    /// 收完后若有待请求目标且未缓存，立即发下一单。
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        while let Ok((key, value)) = self.rx.try_recv() {
            if self.in_flight.as_ref() == Some(&key) {
                self.in_flight = None;
            }
            self.insert(key, value);
            changed = true;
        }
        if self.in_flight.is_none()
            && let Some((path, seconds)) = self.pending.take()
        {
            self.request(path, seconds);
        }
        changed
    }

    /// 换媒体时清掉旧文件的缓存与待请求（在途结果回来后按
    /// 键入缓存，无害且有界；不取消已在跑的第二实例）。
    pub fn clear(&mut self) {
        self.entries.clear();
        self.pending = None;
    }
}
