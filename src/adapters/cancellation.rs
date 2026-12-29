use tokio::sync::watch;
use tokio::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum StopKind {
    Question,
    CallerCancel,
}

#[derive(Clone, Copy, Debug, Default)]
struct State {
    deadline: Option<Instant>,
    kind: Option<StopKind>,
    finished: bool,
    uncertain: bool,
    process_id: Option<u32>,
}

#[derive(Clone, Debug)]
pub(crate) struct Cancellation(watch::Sender<State>);

impl Default for Cancellation {
    fn default() -> Self {
        Self(watch::channel(State::default()).0)
    }
}

impl Cancellation {
    pub(crate) fn cancel(&self) {
        self.stop(StopKind::CallerCancel);
    }

    pub(super) fn stop(&self, kind: StopKind) {
        self.0.send_if_modified(|state| {
            if state.kind == Some(StopKind::Question) && kind == StopKind::CallerCancel {
                state.kind = Some(kind);
                return true;
            }
            if state.deadline.is_some() || state.finished {
                return false;
            }
            state.kind = Some(kind);
            state.deadline = Some(Instant::now() + std::time::Duration::from_secs(3));
            true
        });
    }

    pub(super) fn set_process_id(&self, process_id: u32) {
        self.0
            .send_modify(|state| state.process_id = Some(process_id));
    }

    #[cfg(unix)]
    pub(super) fn process_id(&self) -> Option<u32> {
        self.0.borrow().process_id
    }

    pub(crate) fn finish(&self) {
        self.0.send_modify(|state| state.finished = true);
    }

    pub(crate) fn mark_uncertain(&self) {
        self.0.send_modify(|state| state.uncertain = true);
    }

    pub(crate) fn is_uncertain(&self) -> bool {
        self.0.borrow().uncertain
    }

    #[cfg(test)]
    pub(super) fn is_finished(&self) -> bool {
        self.0.borrow().finished
    }

    pub(crate) fn is_cancelled(&self) -> bool {
        let state = self.0.borrow();
        state.kind == Some(StopKind::CallerCancel)
            || state.deadline.is_some_and(|end| Instant::now() >= end)
    }

    pub(crate) async fn cancelled(&self) {
        let mut receiver = self.0.subscribe();
        tokio::select! {
            _ = receiver.wait_for(|state| state.kind == Some(StopKind::CallerCancel)) => {}
            _ = self.grace_expired() => {}
        }
    }

    pub(super) async fn grace_expired(&self) {
        let mut receiver = self.0.subscribe();
        let _ = receiver.wait_for(|state| state.deadline.is_some()).await;
        let deadline = self.0.borrow().deadline.expect("cancellation deadline");
        tokio::time::sleep_until(deadline).await;
    }
}
