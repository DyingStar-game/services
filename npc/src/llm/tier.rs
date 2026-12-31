//! The size of a model, as its owner declares it (`Settings` of the studio): what the harness
//! asks of it and tells it. A small model (≈ 4 B) is given a short prompt, little to read and
//! only the tools the phrase asks for; a large one is given the whole picture and every tool.
//! A model with no declared size is treated as before (the prompt and limits unchanged).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelTier {
    Small,
    Medium,
    Large,
}

impl ModelTier {
    /// Lines of the recent exchange it is shown, the latest ones.
    pub fn history_lines(self) -> usize {
        match self {
            Self::Small => 4,
            Self::Medium => 8,
            Self::Large => 16,
        }
    }

    /// Memories it is shown.
    pub fn memory_lines(self) -> usize {
        match self {
            Self::Small => 3,
            Self::Medium => 6,
            Self::Large => 12,
        }
    }

    /// Lore passages it is shown, and the characters they may take together.
    pub fn lore_passages(self) -> usize {
        match self {
            Self::Small => 2,
            Self::Medium => 4,
            Self::Large => 8,
        }
    }

    pub fn lore_chars(self) -> usize {
        match self {
            Self::Small => 800,
            Self::Medium => 1_600,
            Self::Large => 3_200,
        }
    }

    /// World facts it is shown.
    pub fn world_facts(self) -> usize {
        match self {
            Self::Small => 2,
            Self::Medium => 4,
            Self::Large => 5,
        }
    }

    /// Lore passages and the characters they may take together, for a model of any size: an
    /// undeclared size gets the medium budget.
    pub fn lore_budget(tier: Option<Self>) -> (usize, usize) {
        let t = tier.unwrap_or(Self::Medium);
        (t.lore_passages(), t.lore_chars())
    }

    /// World facts shown to a model of any size; an undeclared size gets the large one's.
    pub fn world_facts_for(tier: Option<Self>) -> usize {
        tier.unwrap_or(Self::Large).world_facts()
    }

    /// The least tokens it is let generate in a turn: room for a note and a reason.
    pub fn min_tokens(self) -> u32 {
        match self {
            Self::Small => 0,
            Self::Medium => 160,
            Self::Large => 320,
        }
    }

    /// Whether the action tools wait for the phrase to ask them (`gate_actions`): a small model
    /// acts on everything it is told, a large one chooses for itself. `configured` is the
    /// character's own setting, which a medium model keeps.
    pub fn gates_actions(self, configured: bool) -> bool {
        match self {
            Self::Small => true,
            Self::Medium => configured,
            Self::Large => false,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Small => "small",
            Self::Medium => "medium",
            Self::Large => "large",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bigger_model_reads_more_and_chooses_more_for_itself() {
        let all = [ModelTier::Small, ModelTier::Medium, ModelTier::Large];
        assert!(all.windows(2).all(|w| w[0].history_lines() < w[1].history_lines()));
        assert!(all.windows(2).all(|w| w[0].memory_lines() < w[1].memory_lines()));
        assert!(all.windows(2).all(|w| w[0].lore_passages() < w[1].lore_passages()));
        assert!(all.windows(2).all(|w| w[0].lore_chars() < w[1].lore_chars()));
        assert!(all.windows(2).all(|w| w[0].min_tokens() <= w[1].min_tokens()));
        assert!(ModelTier::Small.gates_actions(false), "a small model is always held back");
        assert!(!ModelTier::Large.gates_actions(true), "a large one never is");
        assert!(ModelTier::Medium.gates_actions(true) && !ModelTier::Medium.gates_actions(false));
    }

    #[test]
    fn is_written_in_lower_case() {
        assert_eq!(serde_json::to_string(&ModelTier::Large).unwrap(), "\"large\"");
        assert_eq!(serde_json::from_str::<ModelTier>("\"small\"").unwrap(), ModelTier::Small);
    }
}
