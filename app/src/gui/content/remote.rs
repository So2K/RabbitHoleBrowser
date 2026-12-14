//! Renderer half of Android subframe isolation. Cross-process routing and
//! placement are done in the browser. No pixels travel to an ancestor.

use super::{ContentConfig, Engine, FromContent, Inbox, Rect, ToContent, Worker};
use crate::gui::ipc::embedding::Snapshot;
use rabbithole_engine::{RemoteAnchor, RemoteFrame};
use std::collections::HashSet;

/// Navigation identity includes the request and embedding policy. A new
/// navigation always gets a new serial, even if its URL is unchanged.
#[derive(PartialEq)]
struct Placement {
    id: u64,
    navigation: u64,
    rect: Rect,
    clip: Rect,
    anchor: RemoteAnchor,
    interactive: bool,
    scripts_disabled: bool,
    forms_disabled: bool,
    ancestors: Vec<String>,
    frame_policy: Vec<String>,
}

impl From<&RemoteFrame> for Placement {
    fn from(frame: &RemoteFrame) -> Self {
        Self {
            id: frame.id, navigation: frame.navigation, rect: frame.rect, clip: frame.clip,
            anchor: frame.anchor,
            interactive: frame.interactive, scripts_disabled: frame.scripts_disabled,
            forms_disabled: frame.forms_disabled, ancestors: frame.ancestors.clone(), frame_policy: frame.frame_policy.clone(),
        }
    }
}

#[derive(Default)]
pub(super) struct State {
    enabled: bool,
    pub(super) revision: u64,
    sent: Vec<Placement>,
    denied: HashSet<(u64, u64)>,
}

impl State {
    pub(super) fn has_fixed_child(&self) -> bool {
        self.sent.iter().any(|frame| frame.anchor == RemoteAnchor::Viewport && !frame.clip.is_empty())
    }

    pub(super) fn has_sticky_child(&self) -> bool {
        self.sent.iter().any(|frame| matches!(frame.anchor, RemoteAnchor::Sticky(_)) && !frame.clip.is_empty())
    }

    pub(super) fn configure(engine: &mut Engine, config: &ContentConfig) -> Self {
        if !crate::lab::isolated() { return Self::default(); }
        // A missing grant must still not allow local HTTP(S) frames.
        engine.isolate_frames(config.site.clone().unwrap_or_default());
        if let Some(parent) = &config.embedding {
            engine.set_remote_parent(parent.ancestors.clone(), parent.scripts_disabled, false);
            if parent.forms_disabled { engine.disable_remote_forms(); }
        }
        State { enabled: true, ..Default::default() }
    }

    pub(super) fn reset(&mut self) {
        self.sent.clear();
        self.denied.clear();
        // Keep revisions monotonic across commits in this worker.
    }
}

impl Worker {
    /// A frame load error never synthesizes a document at the target origin.
    /// The owner receives the same completion signal as a successful load.
    pub(super) fn reject_embedding(&mut self) {
        self.pending = None;
        self.navigation_client = None;
        self.awaiting_scripts = false;
        self.load_phase = None;
        self.send(FromContent::Loading(None));
    }

    pub(super) fn sync_remote_frames(&mut self) {
        if !self.remote.enabled { return; }
        let Some(page) = self.page.as_mut() else { return };
        let (frames, denied) = Snapshot::select(page.remote_frame_layers(), &self.remote.denied);
        let next: Vec<_> = frames.iter().map(Placement::from).collect();
        for &(id, navigation) in denied.difference(&self.remote.denied) {
            page.release_remote_request(id, navigation);
            let _ = self.tx.send(Inbox::Ui(ToContent::RemoteLoaded { id, navigation }));
        }
        self.remote.denied = denied;
        if self.remote.sent != next {
            // The outgoing snapshot owns the last full request. Geometry
            // updates carry neither the form data nor a second load grant.
            for frame in frames.iter().filter(|frame| !frame.placement_only) {
                page.release_remote_request(frame.id, frame.navigation);
            }
            self.remote.revision = self.remote.revision.saturating_add(1);
            self.remote.sent = next;
            self.send(FromContent::RemoteFrames(Snapshot { revision: self.remote.revision, frames }));
            // Even a pure clip/placement change needs a matching raster.
            self.dirty = true;
        }
        for message in self.engine.take_remote_messages() {
            self.send(FromContent::RemoteMessage(message));
        }
    }
}
