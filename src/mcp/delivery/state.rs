use super::{Arc, DeliveryTracker, HashMap};
use serde::Serialize;
use std::cmp::Reverse;

use crate::adapters;
use crate::types::AgentKind;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::mcp) enum DeliveryStatus {
    Queued,
    Running,
    Completed,
    Failed,
    Cancelled,
    AwaitingAnswer,
}

#[derive(Clone, Debug, Serialize)]
pub(in crate::mcp) struct DeliveryState {
    pub(in crate::mcp) delivery_id: String,
    pub(in crate::mcp) room_id: String,
    pub(in crate::mcp) seat_id: String,
    pub(in crate::mcp) seat_name: String,
    pub(in crate::mcp) agent: AgentKind,
    pub(in crate::mcp) status: DeliveryStatus,
    pub(in crate::mcp) final_answer: Option<String>,
    pub(in crate::mcp) error: Option<String>,
    pub(in crate::mcp) resume_command: Option<String>,
    pub(in crate::mcp) answer_incomplete: bool,
    pub(in crate::mcp) previous_delivery_uncertain: bool,
    pub(in crate::mcp) question: Option<serde_json::Value>,
    pub(in crate::mcp) uncertain_delivery_id: Option<String>,
    #[serde(skip)]
    pub(in crate::mcp) cancel_requested: bool,
    #[serde(skip)]
    pub(in crate::mcp) cancellation: adapters::Cancellation,
}

impl DeliveryState {
    pub(in crate::mcp) fn terminal(&self) -> bool {
        matches!(
            self.status,
            DeliveryStatus::Completed
                | DeliveryStatus::Failed
                | DeliveryStatus::Cancelled
                | DeliveryStatus::AwaitingAnswer
        )
    }
}

pub(in crate::mcp) fn deliveries_completed(deliveries: &[DeliveryState]) -> bool {
    !deliveries.is_empty() && deliveries.iter().all(DeliveryState::terminal)
}

#[derive(Clone, Debug, Serialize)]
pub(in crate::mcp) struct SendReceipt {
    pub(in crate::mcp) delivery_id: String,
    pub(in crate::mcp) seat_id: String,
    pub(in crate::mcp) seat_name: String,
    pub(in crate::mcp) agent: AgentKind,
    pub(in crate::mcp) accepted: bool,
    pub(in crate::mcp) previous_delivery_uncertain: bool,
    pub(in crate::mcp) uncertain_delivery_id: Option<String>,
    pub(in crate::mcp) resume_command: Option<String>,
    pub(in crate::mcp) error: Option<String>,
}

#[derive(Debug, Serialize)]
pub(in crate::mcp) struct SendMessageOutput {
    pub(in crate::mcp) room_id: String,
    pub(in crate::mcp) deliveries: Vec<SendReceipt>,
}

#[derive(Debug, Serialize)]
pub(in crate::mcp) struct WaitOutput {
    pub(in crate::mcp) room_id: String,
    pub(in crate::mcp) completed: bool,
    pub(in crate::mcp) timed_out: bool,
    pub(in crate::mcp) deliveries: Vec<DeliveryState>,
}

pub(super) type History = HashMap<Arc<str>, Tracked>;

pub(super) struct Tracked {
    pub(super) seq: u64,
    pub(super) delivery: DeliveryState,
}

pub(super) struct Targets<'a> {
    pub(super) tracker: &'a DeliveryTracker,
    pub(super) room: String,
    pub(super) ids: Vec<Arc<str>>,
}

impl Targets<'_> {
    pub(super) fn snapshots(&self) -> Vec<DeliveryState> {
        let states = self.tracker.states.borrow();
        self.ids
            .iter()
            .map(|id| states[id].delivery.clone())
            .collect()
    }
}

impl Drop for Targets<'_> {
    fn drop(&mut self) {
        self.ids.clear();
        self.tracker.states.send_if_modified(|states| {
            evict(states, &self.room);
            false
        });
    }
}

pub(super) fn ordered(states: &History, room: &str) -> Vec<Arc<str>> {
    let mut items = states
        .iter()
        .filter(|(_, item)| item.delivery.room_id == room)
        .collect::<Vec<_>>();
    items.sort_unstable_by_key(|(_, item)| (item.delivery.terminal(), Reverse(item.seq)));
    items.into_iter().map(|(id, _)| id.clone()).collect()
}

pub(super) fn evict(states: &mut History, room: &str) {
    let ids = ordered(states, room);
    let active = ids.partition_point(|id| !states[id].delivery.terminal());
    for id in ids.into_iter().skip(active + 64) {
        if Arc::strong_count(&id) == 2 {
            states.remove(&id);
        }
    }
}
