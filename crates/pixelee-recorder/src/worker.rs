// SPDX-License-Identifier: GPL-2.0-only

//! Writing screenshots as PNG on a thread of their own, so saving never blocks the UI.

use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::thread::{self, JoinHandle};

use pixelee_codecs::encode_frame_bytes;
use pixelee_core::{Image, Sprite};

/// The most screenshots waiting to be written; more are dropped.
pub const SHOT_QUEUE: usize = 8;

pub(crate) struct ShotJob {
    pub path: PathBuf,
    pub image: Image,
}

fn write_png(job: ShotJob) {
    let Ok(sprite) = Sprite::from_image(job.image) else {
        return;
    };
    if let Ok(png) = encode_frame_bytes(&sprite, 0, "png") {
        let _ = fs::write(job.path, png);
    }
}

fn run(jobs: Receiver<ShotJob>) {
    for job in jobs {
        write_png(job);
    }
}

pub(crate) struct ShotWorker {
    sender: Option<SyncSender<ShotJob>>,
    waiting: Option<Receiver<ShotJob>>,
    thread: Option<JoinHandle<()>>,
}

impl ShotWorker {
    /// A worker that queues but writes nothing until [`Self::resume`].
    pub fn paused() -> Self {
        let (sender, receiver) = sync_channel(SHOT_QUEUE);
        Self {
            sender: Some(sender),
            waiting: Some(receiver),
            thread: None,
        }
    }

    pub fn resume(&mut self) {
        if let Some(receiver) = self.waiting.take() {
            self.thread = thread::Builder::new()
                .name("pixelee-recorder-shots".into())
                .spawn(move || run(receiver))
                .ok();
        }
    }

    /// Queues `job`, or drops it and returns `false` when [`SHOT_QUEUE`] are waiting.
    pub fn submit(&self, job: ShotJob) -> bool {
        match &self.sender {
            Some(sender) => match sender.try_send(job) {
                Ok(()) => true,
                Err(TrySendError::Full(_) | TrySendError::Disconnected(_)) => false,
            },
            None => false,
        }
    }

    /// Writes everything queued, then stops.
    pub fn finish(&mut self) {
        self.resume();
        self.sender = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for ShotWorker {
    fn drop(&mut self) {
        self.finish();
    }
}
