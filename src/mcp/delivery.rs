mod state;
mod worker;
pub(super) use state::{
    DeliveryState, DeliveryStatus, SendMessageOutput, SendReceipt, WaitOutput, deliveries_completed,
};
#[cfg(test)]
use worker::native_session_outcome;
use worker::run_seat_worker;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use tokio::sync::{Mutex, mpsc, watch};

use super::ConferMcp;
use super::api::{
    CancelDeliveryArgs, ClearUncertainDeliveryArgs, SendMessageArgs, WaitOutputArgs, timestamp,
};
use crate::adapters::{self, Invocation};
use crate::state::{StateStore, canonical_workspace, mark_seat_dispatch, seat_dispatch_id};
#[cfg(test)]
use crate::types::AgentKind;
use crate::types::{RoomRecord, SeatRecord, SeatStatus};

const DEFAULT_WAIT_MS: u64 = 120_000;
const MAX_WAIT_MS: u64 = 600_000;
const CANCEL_WAIT_MS: u64 = 8_000;

#[derive(Clone)]
struct QueuedDelivery {
    delivery_id: String,
    room_id: String,
    seat_id: String,
    message: String,
    workspace: PathBuf,
    cancellation: adapters::Cancellation,
}

#[cfg(test)]
pub(super) struct WorkerProbe(mpsc::UnboundedReceiver<QueuedDelivery>);

#[cfg(test)]
impl WorkerProbe {
    pub(super) async fn closed(&mut self) -> bool {
        self.0.recv().await.is_none()
    }
}

#[derive(Clone)]
struct DeliveryTracker {
    states: watch::Sender<state::History>,
    seq: Arc<std::sync::atomic::AtomicU64>,
}

impl DeliveryTracker {
    fn new() -> Self {
        Self {
            states: watch::channel(HashMap::new()).0,
            seq: Default::default(),
        }
    }

    fn subscribe(&self) -> watch::Receiver<state::History> {
        self.states.subscribe()
    }

    #[cfg(test)]
    fn subscriber_count(&self) -> usize {
        self.states.receiver_count()
    }

    fn insert(&self, delivery: DeliveryState) {
        self.states.send_modify(|states| {
            let seq = self.seq.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let room = delivery.room_id.clone();
            let id = Arc::from(delivery.delivery_id.as_str());
            states.insert(id, state::Tracked { seq, delivery });
            state::evict(states, &room);
        });
    }

    fn update(&self, delivery_id: &str, update: impl FnOnce(&mut DeliveryState)) {
        self.states.send_if_modified(|states| {
            let Some(item) = states.get_mut(delivery_id) else {
                return false;
            };
            let active = !item.delivery.terminal();
            update(&mut item.delivery);
            if active && item.delivery.terminal() {
                item.seq = self.seq.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let room = item.delivery.room_id.clone();
                state::evict(states, &room);
            }
            true
        });
    }

    fn set_running(&self, delivery_id: &str) -> bool {
        let mut started = false;
        self.update(delivery_id, |delivery| {
            if delivery.status == DeliveryStatus::Queued {
                delivery.status = DeliveryStatus::Running;
                started = true;
            }
        });
        started
    }

    fn cancel(&self, delivery_id: &str) {
        self.update(delivery_id, |delivery| {
            if !delivery.terminal() {
                delivery.cancellation.cancel();
                delivery.cancel_requested = delivery.cancellation.is_cancelled();
                if delivery.status == DeliveryStatus::Queued {
                    delivery.status = DeliveryStatus::Cancelled;
                }
            }
        });
    }

    fn set_failed(&self, delivery_id: &str, error: String) {
        self.update(delivery_id, |delivery| {
            if delivery.terminal() {
                return;
            }
            delivery.status = if delivery.cancel_requested {
                DeliveryStatus::Cancelled
            } else {
                DeliveryStatus::Failed
            };
            delivery.final_answer = None;
            delivery.error = Some(error);
        });
    }

    fn finish(
        &self,
        delivery_id: &str,
        mismatch: Option<String>,
        persistence_error: Option<String>,
        output: adapters::AdapterOutput,
        resume_command: Option<String>,
    ) {
        self.update(delivery_id, |delivery| {
            delivery.resume_command = resume_command;
            finish_delivery(
                delivery,
                mismatch,
                persistence_error,
                output.error,
                output.answer,
            );
            delivery.question = output.question;
            if delivery.question.is_some() && delivery.error.is_none() && !delivery.cancel_requested
            {
                delivery.status = DeliveryStatus::AwaitingAnswer;
            }
        });
    }

    fn targets(&self, room_id: &str, requested: &[String]) -> Result<state::Targets<'_>> {
        let map = self.states.borrow();
        let mut ids = Vec::new();
        if requested.is_empty() {
            ids = state::ordered(&map, room_id);
        }
        for id in requested {
            let (key, _) = map
                .get_key_value(id.as_str())
                .filter(|(_, item)| item.delivery.room_id == room_id)
                .with_context(|| format!("delivery '{id}' is unknown in room '{room_id}'"))?;
            ids.push(key.clone());
        }
        Ok(state::Targets {
            tracker: self,
            room: room_id.to_owned(),
            ids,
        })
    }

    #[cfg(test)]
    fn snapshots(&self, room_id: &str, requested: &[String]) -> Result<Vec<DeliveryState>> {
        Ok(self.targets(room_id, requested)?.snapshots())
    }
}

type Worker = mpsc::UnboundedSender<QueuedDelivery>;
type Workers = HashMap<String, Worker>;

#[derive(Clone)]
pub(super) struct DeliveryRuntime {
    pub(super) activity: Option<Arc<crate::mcp::activity::Instance>>,
    deliveries: DeliveryTracker,
    workers: Arc<Mutex<Workers>>,
}

impl DeliveryRuntime {
    pub(super) fn new() -> Self {
        Self {
            deliveries: DeliveryTracker::new(),
            activity: None,
            workers: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub(super) async fn reserve_retirement(&self, room: &str, seat: &str) -> Result<impl Drop> {
        let mut workers = self.workers.lock().await;
        if self.deliveries.states.borrow().values().any(|item| {
            let delivery = &item.delivery;
            delivery.room_id == room && delivery.seat_id == seat && !delivery.terminal()
        }) {
            bail!("seat_busy: seat '{seat}' has pending work");
        }
        workers.remove(&seat_key(room, seat));
        Ok(workers)
    }

    #[cfg(test)]
    pub(super) async fn register_worker(&self, room_id: &str, seat_id: &str) -> WorkerProbe {
        let (sender, receiver) = mpsc::unbounded_channel();
        self.workers
            .lock()
            .await
            .insert(seat_key(room_id, seat_id), sender);
        WorkerProbe(receiver)
    }

    #[cfg(test)]
    pub(super) async fn has_worker(&self, room_id: &str, seat_id: &str) -> bool {
        self.workers
            .lock()
            .await
            .contains_key(&seat_key(room_id, seat_id))
    }

    #[cfg(test)]
    pub(super) fn insert_test_delivery(&self, delivery: DeliveryState) {
        self.deliveries.insert(delivery);
    }
}

impl ConferMcp {
    pub(super) fn clear_uncertain_delivery_inner(
        &self,
        args: ClearUncertainDeliveryArgs,
    ) -> Result<super::api::RoomOutput> {
        let workspace = canonical_workspace(&args.workspace)?;
        let room = self.store.room_for_workspace(&args.room_id, &workspace)?;
        let seat = ConferMcp::resolve_seat(&room, &args.seat)?;
        let lease = self.store.try_acquire_seat_lease(&room.id, &seat.id)?;
        if let Some(id) = seat_dispatch_id(&lease)? {
            if id != args.delivery_id {
                bail!(
                    "uncertain delivery changed for seat '{}' in room '{}'. Inspect native work again before clearing it",
                    seat.name,
                    room.id
                );
            }
            lease.set_len(0)?;
        }
        drop(lease);
        Ok(super::api::RoomOutput {
            room: super::api::room_view(&room, &self.store),
            priority_seat_id: Some(seat.id.clone()),
        })
    }

    pub(super) async fn send_message_inner(
        &self,
        args: SendMessageArgs,
    ) -> Result<SendMessageOutput> {
        if args.message.trim().is_empty() {
            bail!("message must not be empty");
        }
        let workspace = canonical_workspace(&args.workspace)?;
        let mut workers = self.runtime.workers.lock().await;
        let room = self.store.room_for_workspace(&args.room_id, &workspace)?;
        let seats = resolve_recipients(&room, &args.recipients)?;
        let mut receipts = Vec::new();
        for seat in seats {
            receipts.push(self.enqueue_delivery(&room, seat, &args.message, &mut workers));
        }
        Ok(SendMessageOutput {
            room_id: room.id,
            deliveries: receipts,
        })
    }

    fn enqueue_delivery(
        &self,
        room: &RoomRecord,
        seat: &SeatRecord,
        message: &str,
        workers: &mut Workers,
    ) -> SendReceipt {
        let readiness = adapters::check_readiness(seat.agent);
        let mut error = (!readiness.locally_ready).then(|| {
            readiness
                .reason
                .unwrap_or_else(|| "agent is not locally ready".into())
        });
        let uncertain_delivery_id = self.store.uncertain_delivery_id(&room.id, &seat.id);
        let previous_delivery_uncertain = uncertain_delivery_id.is_some();
        let resume_command = seat
            .native_session_id
            .as_deref()
            .and_then(|id| adapters::resume_command(seat.agent, &room.workspace, id));
        if previous_delivery_uncertain {
            error = Some(uncertain_delivery_error(
                room,
                seat,
                resume_command.as_deref(),
            ));
        }
        let delivery_id = uuid::Uuid::new_v4().to_string();
        let cancellation = adapters::Cancellation::default();
        self.runtime.deliveries.insert(DeliveryState {
            delivery_id: delivery_id.clone(),
            room_id: room.id.clone(),
            seat_id: seat.id.clone(),
            seat_name: seat.name.clone(),
            agent: seat.agent,
            status: if error.is_some() {
                DeliveryStatus::Failed
            } else {
                DeliveryStatus::Queued
            },
            final_answer: None,
            error: error.clone(),
            resume_command: resume_command.clone(),
            answer_incomplete: false,
            previous_delivery_uncertain,
            question: None,
            uncertain_delivery_id: uncertain_delivery_id.clone(),
            cancel_requested: false,
            cancellation: cancellation.clone(),
        });
        if error.is_none() {
            let queued = QueuedDelivery {
                delivery_id: delivery_id.clone(),
                room_id: room.id.clone(),
                seat_id: seat.id.clone(),
                message: message.to_string(),
                workspace: PathBuf::from(&room.workspace),
                cancellation,
            };
            let sender = self.worker_sender(workers, seat_key(&room.id, &seat.id));
            if sender.send(queued).is_err() {
                let failure = format!("queue worker for seat '{}' stopped", seat.name);
                self.runtime
                    .deliveries
                    .set_failed(&delivery_id, failure.clone());
                error = Some(failure);
            }
        }
        SendReceipt {
            delivery_id,
            seat_id: seat.id.clone(),
            seat_name: seat.name.clone(),
            agent: seat.agent,
            accepted: error.is_none(),
            previous_delivery_uncertain,
            uncertain_delivery_id,
            resume_command,
            error,
        }
    }

    fn worker_sender(&self, workers: &mut Workers, key: String) -> Worker {
        if let Some(sender) = workers.get(&key)
            && !sender.is_closed()
        {
            return sender.clone();
        }
        let (sender, receiver) = mpsc::unbounded_channel();
        tokio::spawn(run_seat_worker(
            receiver,
            self.store.clone(),
            self.runtime.deliveries.clone(),
            self.runtime.activity.clone(),
        ));
        workers.insert(key, sender.clone());
        sender
    }

    pub(super) async fn cancel_delivery_inner(
        &self,
        args: CancelDeliveryArgs,
    ) -> Result<WaitOutput> {
        if args.delivery_ids.is_empty() {
            bail!("{}", super::input::empty_cancel_delivery_ids_error());
        }
        let workspace = canonical_workspace(&args.workspace)?;
        self.store.room_for_workspace(&args.room_id, &workspace)?;
        let mut updates = self.runtime.deliveries.subscribe();
        let tracker = &self.runtime.deliveries;
        let targets = tracker.targets(&args.room_id, &args.delivery_ids)?;
        for id in &targets.ids {
            tracker.cancel(id);
        }
        let deadline = tokio::time::Instant::now() + Duration::from_millis(CANCEL_WAIT_MS);
        loop {
            let mut deliveries = targets.snapshots();
            let completed = deliveries_completed(&deliveries);
            let timed_out = !completed && tokio::time::Instant::now() >= deadline;
            if timed_out {
                for delivery in deliveries
                    .iter_mut()
                    .filter(|delivery| !delivery.terminal())
                {
                    delivery.previous_delivery_uncertain = true;
                    delivery.uncertain_delivery_id = Some(delivery.delivery_id.clone());
                    delivery.error = Some("Delivery cleanup exceeded 8 seconds.".into());
                }
            }
            if completed || timed_out {
                return Ok(WaitOutput {
                    room_id: args.room_id,
                    completed,
                    timed_out,
                    deliveries,
                });
            }
            tokio::select! {
                _ = updates.changed() => {}
                _ = tokio::time::sleep_until(deadline) => {}
            }
        }
    }

    pub(super) async fn wait_output_inner(&self, args: WaitOutputArgs) -> Result<WaitOutput> {
        let workspace = canonical_workspace(&args.workspace)?;
        self.store.room_for_workspace(&args.room_id, &workspace)?;
        let timeout_ms = args.timeout_ms.unwrap_or(DEFAULT_WAIT_MS).min(MAX_WAIT_MS);
        let deadline = tokio::time::Instant::now() + Duration::from_millis(timeout_ms);
        let mut updates = self.runtime.deliveries.subscribe();
        let tracker = &self.runtime.deliveries;
        let targets = tracker.targets(&args.room_id, &args.delivery_ids)?;
        loop {
            let deliveries = targets.snapshots();
            let empty = args.delivery_ids.is_empty() && deliveries.is_empty();
            let completed = deliveries_completed(&deliveries);
            let timed_out = !empty && !completed && tokio::time::Instant::now() >= deadline;
            if empty || completed || timed_out || timeout_ms == 0 {
                return Ok(WaitOutput {
                    room_id: args.room_id,
                    completed,
                    timed_out,
                    deliveries,
                });
            }
            tokio::select! {
                _ = updates.changed() => {}
                _ = tokio::time::sleep_until(deadline) => {}
            }
        }
    }
}

fn uncertain_delivery_error(
    room: &RoomRecord,
    seat: &SeatRecord,
    resume_command: Option<&str>,
) -> String {
    format!(
        "previous_delivery_uncertain: room '{}', seat '{}' ({}). Inspect native work, then call clear_uncertain_delivery with the uncertain delivery ID. Resume command: {}",
        room.id,
        seat.name,
        seat.agent.id(),
        resume_command.unwrap_or("unavailable. Inspect the native agent store")
    )
}

fn seat_key(room_id: &str, seat_id: &str) -> String {
    format!("{room_id}:{seat_id}")
}

fn resolve_recipients<'a>(
    room: &'a RoomRecord,
    recipients: &[String],
) -> Result<Vec<&'a SeatRecord>> {
    if recipients.is_empty() {
        bail!("{}", super::input::empty_recipients_error());
    }
    if recipients.iter().any(|recipient| recipient == "*") {
        if recipients.len() != 1 {
            bail!("recipient '*' must be used alone");
        }
        let seats = room
            .seats
            .iter()
            .filter(|seat| seat.status == SeatStatus::Active)
            .collect::<Vec<_>>();
        if seats.is_empty() {
            bail!("room '{}' has no active seats", room.id);
        }
        return Ok(seats);
    }
    let mut seen = HashSet::new();
    let mut seats = Vec::new();
    for recipient in recipients {
        let seat = ConferMcp::resolve_seat(room, recipient)?;
        if seat.status == SeatStatus::Retired {
            bail!("seat '{}' is retired", seat.name);
        }
        if seen.insert(&seat.id) {
            seats.push(seat);
        }
    }
    Ok(seats)
}

fn finish_delivery(
    delivery: &mut DeliveryState,
    mismatch: Option<String>,
    persistence_error: Option<String>,
    output_error: Option<String>,
    answer: Option<String>,
) {
    if delivery.cancel_requested && delivery.status == DeliveryStatus::Running {
        delivery.status = DeliveryStatus::Cancelled;
        delivery.answer_incomplete = answer.is_some();
        delivery.final_answer = answer;
        delivery.error = mismatch.or(persistence_error).or(output_error);
        return;
    }
    if output_error.is_none() {
        delivery.final_answer = answer;
    }
    if delivery.status != DeliveryStatus::Running {
        return;
    }
    if let Some(error) = mismatch.or(persistence_error).or(output_error) {
        delivery.status = DeliveryStatus::Failed;
        delivery.error = Some(error);
    } else {
        delivery.status = DeliveryStatus::Completed;
    }
}

#[cfg(test)]
mod tests;

#[cfg(all(test, unix))]
mod safety_tests;

#[cfg(all(test, unix))]
mod question_tests;

#[cfg(all(test, unix))]
mod runtime_tests;
