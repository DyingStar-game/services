//! Compteurs du harnais (lot 8), exposés par `GET /api/admin/llm`.
//!
//! En mémoire, remis à zéro au redémarrage : ils servent à régler un modèle et
//! un budget (latence, taux de repli), pas à l'audit — celui-ci est dans
//! `npc_events` (`llm_turn`, `llm_fallback`).

use std::{
    collections::{HashMap, VecDeque},
    sync::{
        atomic::{AtomicU64, Ordering::Relaxed},
        Mutex,
    },
};

use serde::Serialize;
use uuid::Uuid;

use std::time::{Duration, Instant};

use super::{Decision, LlmError};

/// Latences gardées pour les percentiles (les plus récentes).
const WINDOW: usize = 200;

#[derive(Default)]
pub struct LlmStats {
    ok: AtomicU64,
    retried: AtomicU64,
    timeouts: AtomicU64,
    backend_errors: AtomicU64,
    rejected: AtomicU64,
    other_errors: AtomicU64,
    tokens_in: AtomicU64,
    tokens_out: AtomicU64,
    latencies_ms: Mutex<VecDeque<u32>>,
    by_npc: Mutex<HashMap<Uuid, NpcUsage>>,
}

/// What one NPC's turns cost since the model was set.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NpcUsage {
    pub turns: u64,
    pub fallbacks: u64,
    pub tokens_in: u64,
    pub tokens_out: u64,
    #[serde(skip)]
    latency_ms_total: u64,
    /// The 24 h slice the budget counts in: when it began, and what it spent.
    #[serde(skip)]
    slice: Option<(Instant, u64)>,
    /// The budget said no in this slice (told once).
    #[serde(skip)]
    told: bool,
}

/// Where an NPC stands against its daily token budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Budget {
    /// It may take a turn.
    Open,
    /// Spent: it stays scripted. `first`: this is the first refusal of the slice.
    Spent { first: bool },
}

/// How long a budget slice lasts.
const SLICE: Duration = Duration::from_secs(24 * 3600);

impl NpcUsage {
    /// Mean time a successful turn took.
    pub fn mean_latency_ms(&self) -> Option<u64> {
        let ok = self.turns.saturating_sub(self.fallbacks);
        (ok > 0).then(|| self.latency_ms_total / ok)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatsSnapshot {
    /// Tours tentés (réussis + replis).
    pub turns: u64,
    pub ok: u64,
    /// Réussis au second essai (sortie invalide au premier).
    pub retried: u64,
    /// Replis sur le comportement scripté, par cause.
    pub fallbacks: Fallbacks,
    /// `replis / tours`, 0 s'il n'y a pas eu de tour.
    pub fallback_rate: f64,
    pub tokens_in: u64,
    pub tokens_out: u64,
    pub latency_ms: Latency,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Fallbacks {
    pub timeout: u64,
    /// Réseau, statut HTTP ou réponse illisible : le backend ne répond pas bien.
    pub backend: u64,
    /// Sortie du modèle rejetée par le validateur, deux fois.
    pub rejected: u64,
    pub other: u64,
    pub total: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Latency {
    /// Nombre de tours réussis dans la fenêtre.
    pub samples: usize,
    pub p50: Option<u32>,
    pub p95: Option<u32>,
}

impl LlmStats {
    pub fn record_ok(&self, d: &Decision) {
        self.ok.fetch_add(1, Relaxed);
        if d.attempts > 1 {
            self.retried.fetch_add(1, Relaxed);
        }
        self.tokens_in.fetch_add(u64::from(d.prompt_tokens.unwrap_or(0)), Relaxed);
        self.tokens_out.fetch_add(u64::from(d.completion_tokens.unwrap_or(0)), Relaxed);
        let mut w = self.latencies_ms.lock().unwrap();
        if w.len() == WINDOW {
            w.pop_front();
        }
        w.push_back(d.latency.as_millis().min(u128::from(u32::MAX)) as u32);
    }

    pub fn record_err(&self, e: &LlmError) {
        let counter = match e {
            LlmError::Timeout => &self.timeouts,
            LlmError::Http(_) | LlmError::Status { .. } | LlmError::BadResponse(_) => &self.backend_errors,
            LlmError::Rejected(_) => &self.rejected,
            _ => &self.other_errors,
        };
        counter.fetch_add(1, Relaxed);
    }

    /// The same turn, charged to the NPC that took it.
    pub fn charge_ok(&self, npc: Uuid, d: &Decision) {
        let mut m = self.by_npc.lock().unwrap();
        let u = m.entry(npc).or_default();
        u.turns += 1;
        u.tokens_in += u64::from(d.prompt_tokens.unwrap_or(0));
        u.tokens_out += u64::from(d.completion_tokens.unwrap_or(0));
        u.latency_ms_total += d.latency.as_millis().min(u128::from(u32::MAX)) as u64;
        let spent = u64::from(d.prompt_tokens.unwrap_or(0)) + u64::from(d.completion_tokens.unwrap_or(0));
        let slice = u.slice.get_or_insert((Instant::now(), 0));
        slice.1 += spent;
    }

    /// May this NPC take a model turn now? `limit` 0: always.
    pub fn budget(&self, npc: Uuid, limit: u64, now: Instant) -> Budget {
        if limit == 0 {
            return Budget::Open;
        }
        let mut m = self.by_npc.lock().unwrap();
        let u = m.entry(npc).or_default();
        if u.slice.is_some_and(|(at, _)| now.duration_since(at) >= SLICE) {
            u.slice = None;
            u.told = false;
        }
        if u.slice.is_none_or(|(_, spent)| spent < limit) {
            return Budget::Open;
        }
        let first = !u.told;
        u.told = true;
        Budget::Spent { first }
    }

    pub fn charge_fallback(&self, npc: Uuid) {
        let mut m = self.by_npc.lock().unwrap();
        let u = m.entry(npc).or_default();
        u.turns += 1;
        u.fallbacks += 1;
    }

    /// The NPCs that spent the most tokens, the costliest first.
    pub fn costliest(&self, n: usize) -> Vec<(Uuid, NpcUsage)> {
        let mut all: Vec<_> = self.by_npc.lock().unwrap().iter().map(|(k, v)| (*k, v.clone())).collect();
        all.sort_by_key(|(_, u)| std::cmp::Reverse(u.tokens_in + u.tokens_out));
        all.truncate(n);
        all
    }

    pub fn snapshot(&self) -> StatsSnapshot {
        let mut sorted: Vec<u32> = self.latencies_ms.lock().unwrap().iter().copied().collect();
        sorted.sort_unstable();
        let pct = |p: f64| (!sorted.is_empty()).then(|| sorted[(((sorted.len() - 1) as f64) * p).round() as usize]);
        let fb = Fallbacks {
            timeout: self.timeouts.load(Relaxed),
            backend: self.backend_errors.load(Relaxed),
            rejected: self.rejected.load(Relaxed),
            other: self.other_errors.load(Relaxed),
            total: 0,
        };
        let total = fb.timeout + fb.backend + fb.rejected + fb.other;
        let ok = self.ok.load(Relaxed);
        let turns = ok + total;
        StatsSnapshot {
            turns,
            ok,
            retried: self.retried.load(Relaxed),
            fallbacks: Fallbacks { total, ..fb },
            fallback_rate: if turns == 0 { 0.0 } else { total as f64 / turns as f64 },
            tokens_in: self.tokens_in.load(Relaxed),
            tokens_out: self.tokens_out.load(Relaxed),
            latency_ms: Latency { samples: sorted.len(), p50: pct(0.50), p95: pct(0.95) },
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::llm::{validate::Rejection, Intent};

    fn ok(ms: u64, attempts: u8) -> Decision {
        Decision {
            intent: Intent::NoOp,
            note: None,
            reason: None,
            attempts,
            latency: Duration::from_millis(ms),
            prompt_tokens: Some(300),
            completion_tokens: Some(20),
        }
    }

    #[test]
    fn empty_stats_are_zero_not_nan() {
        let s = LlmStats::default().snapshot();
        assert_eq!((s.turns, s.fallback_rate), (0, 0.0));
        assert_eq!((s.latency_ms.p50, s.latency_ms.p95), (None, None));
    }

    #[test]
    fn counts_successes_retries_and_each_kind_of_fallback() {
        let st = LlmStats::default();
        st.record_ok(&ok(100, 1));
        st.record_ok(&ok(300, 2));
        st.record_err(&LlmError::Timeout);
        st.record_err(&LlmError::Http("x".into()));
        st.record_err(&LlmError::Status { status: 500, body: String::new() });
        st.record_err(&LlmError::Rejected(Rejection::EmptyText));
        st.record_err(&LlmError::Disabled);
        let s = st.snapshot();
        assert_eq!((s.turns, s.ok, s.retried), (7, 2, 1));
        assert_eq!(s.fallbacks, Fallbacks { timeout: 1, backend: 2, rejected: 1, other: 1, total: 5 });
        assert!((s.fallback_rate - 5.0 / 7.0).abs() < 1e-9);
        assert_eq!((s.tokens_in, s.tokens_out), (600, 40));
    }

    #[test]
    fn turns_are_charged_to_their_npc_and_the_costliest_come_first() {
        let st = LlmStats::default();
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        st.charge_ok(a, &ok(100, 1));
        st.charge_ok(b, &ok(200, 1));
        st.charge_ok(b, &ok(400, 1));
        st.charge_fallback(a);
        let top = st.costliest(5);
        assert_eq!(top[0].0, b);
        assert_eq!((top[0].1.turns, top[0].1.tokens_in, top[0].1.mean_latency_ms()), (2, 600, Some(300)));
        assert_eq!((top[1].1.turns, top[1].1.fallbacks), (2, 1));
        assert_eq!(st.costliest(1).len(), 1);
    }

    #[test]
    fn percentiles_use_the_latest_window_only() {
        let st = LlmStats::default();
        for ms in 1..=100 {
            st.record_ok(&ok(ms, 1));
        }
        let l = st.snapshot().latency_ms;
        assert_eq!((l.samples, l.p50, l.p95), (100, Some(51), Some(95)));
        // Au-delà de la fenêtre, les plus anciennes sortent.
        for _ in 0..WINDOW {
            st.record_ok(&ok(7, 1));
        }
        let l = st.snapshot().latency_ms;
        assert_eq!((l.samples, l.p50, l.p95), (WINDOW, Some(7), Some(7)));
    }

    #[test]
    fn an_npc_that_spent_its_days_tokens_waits_for_the_next_slice() {
        let (stats, npc) = (LlmStats::default(), Uuid::new_v4());
        let t0 = Instant::now();
        let d = ok(10, 1); // 320 tokens
        assert_eq!(stats.budget(npc, 0, t0), Budget::Open, "no limit");
        assert_eq!(stats.budget(npc, 500, t0), Budget::Open);
        stats.charge_ok(npc, &d);
        assert_eq!(stats.budget(npc, 500, t0), Budget::Open, "320 of 500");
        stats.charge_ok(npc, &d);
        assert_eq!(stats.budget(npc, 500, t0), Budget::Spent { first: true });
        assert_eq!(stats.budget(npc, 500, t0), Budget::Spent { first: false }, "told once");
        assert_eq!(stats.budget(Uuid::new_v4(), 500, t0), Budget::Open, "another NPC");
        assert_eq!(stats.budget(npc, 500, t0 + Duration::from_secs(24 * 3600 + 1)), Budget::Open, "a new slice");
    }
}
