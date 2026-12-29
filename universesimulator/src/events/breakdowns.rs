//! A machine is out of order until a player repairs it (ADR 0020).

use async_trait::async_trait;

use super::{Event, Family, Kind, Source, Span, Text};
use crate::db::machines;
use crate::error::Result;
use crate::simulation::breakdowns::machine_name;

pub struct Breakdowns;
const ID: &str = "breakdown";

#[async_trait]
impl Source for Breakdowns {
    fn kind(&self) -> Kind {
        Kind { id: ID, family: Family::Technical, name: Text { en: "Breakdown", fr: "Panne" }, foreseen: false }
    }

    async fn events(&self, span: &Span<'_>) -> Result<Vec<Event>> {
        let open = machines::open_in(&span.st.pool, span.federation.id).await?;
        let known: std::collections::HashSet<_> = span.villages.iter().map(|v| v.id).collect();
        Ok(open
            .into_iter()
            .filter(|b| known.contains(&b.village_id))
            .map(|b| {
                let name = machine_name(&b.kind);
                Event {
                    id: b.id.to_string(),
                    kind: ID,
                    village_id: b.village_id,
                    from: b.broken_at.unix_timestamp(),
                    to: None,
                    village_hour: None,
                    subject: Some(Text { en: name.en, fr: name.fr }),
                }
            })
            .collect())
    }
}
