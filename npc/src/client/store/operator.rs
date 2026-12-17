//! What the owner sets by hand: tasks given to an NPC, workplaces, overrides over a role,
//! the model's settings. Part of the client's store (`super`), which keeps the rest.

use super::*;

/// A task given by hand to one of its NPCs (the admin panel, its owner):
/// played by the NPC's brain in place of what it was doing.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub id: i64,
    pub npc_id: Uuid,
    pub kind: String,
    pub params: serde_json::Value,
    pub force_online: bool,
    /// `pending`, `running`, `done`, `failed`, `timeout`, `cancelled`.
    pub status: String,
    pub error: Option<String>,
    pub created_by: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub started_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub finished_at: Option<OffsetDateTime>,
}

impl Task {
    pub fn is_open(&self) -> bool {
        matches!(self.status.as_str(), "pending" | "running")
    }
}

fn task_of(r: &AnyRow) -> Task {
    let at = |c: &str| r.get::<Option<String>, _>(c).as_deref().map(parse_at);
    Task {
        id: r.get("id"),
        npc_id: r.get::<String, _>("npc_id").parse().unwrap_or_default(),
        kind: r.get("kind"),
        params: serde_json::from_str(&r.get::<String, _>("params")).unwrap_or_default(),
        force_online: r.get::<i64, _>("force_online") != 0,
        status: r.get("status"),
        error: r.get("error"),
        created_by: r.get("created_by"),
        created_at: parse_at(&r.get::<String, _>("created_at")),
        started_at: at("started_at"),
        finished_at: at("finished_at"),
    }
}

/// The warehouse a Mining village's storekeepers work at, set by hand.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Workplace {
    pub village_code: String,
    pub warehouse_id: Uuid,
    pub warehouse_code: Option<String>,
    pub scenename: Option<String>,
    /// Always `manual`: the client finds the others itself (the nearest seen).
    pub source: &'static str,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
    pub updated_by: Option<String>,
}

fn workplace_of(r: &AnyRow) -> Workplace {
    Workplace {
        village_code: r.get("village"),
        warehouse_id: r.get::<String, _>("warehouse_id").parse().unwrap_or_default(),
        warehouse_code: r.get("warehouse_code"),
        scenename: r.get("scenename"),
        source: "manual",
        updated_at: parse_at(&r.get::<String, _>("updated_at")),
        updated_by: r.get("updated_by"),
    }
}

/// Tasks listed for an NPC.
pub const TASKS_LISTED: i64 = 100;

impl Store {
    /// Tasks that were running when the client stopped: they did not finish.
    pub(super) async fn tasks_interrupted(&self) -> Result<()> {
        sqlx::query(
            "UPDATE tasks SET status = 'failed', error = 'the client stopped', finished_at = $1
             WHERE status = 'running'",
        )
        .bind(now())
        .execute(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    pub async fn create_task(
        &self,
        npc: Uuid,
        kind: &str,
        params: &serde_json::Value,
        force_online: bool,
        by: Option<&str>,
    ) -> Result<Task> {
        let row = sqlx::query(
            "INSERT INTO tasks (npc_id, kind, params, force_online, status, created_by, created_at)
             VALUES ($1, $2, $3, $4, 'pending', $5, $6) RETURNING *",
        )
        .bind(npc.to_string())
        .bind(kind)
        .bind(params.to_string())
        .bind(i64::from(force_online))
        .bind(by)
        .bind(now())
        .fetch_one(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(task_of(&row))
    }

    /// Open tasks first, then the most recent finished ones.
    pub async fn tasks(&self, npc: Uuid) -> Result<Vec<Task>> {
        let rows = sqlx::query(
            "SELECT * FROM tasks WHERE npc_id = $1
             ORDER BY (status IN ('pending', 'running')) DESC, id DESC LIMIT $2",
        )
        .bind(npc.to_string())
        .bind(TASKS_LISTED)
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(task_of).collect())
    }

    pub async fn task(&self, id: i64) -> Result<Option<Task>> {
        let row = sqlx::query("SELECT * FROM tasks WHERE id = $1")
            .bind(id)
            .fetch_optional(&self.pool)
            .await
            .map_err(db_err)?;
        Ok(row.as_ref().map(task_of))
    }

    /// The oldest pending task of an NPC.
    pub async fn next_task(&self, npc: Uuid) -> Result<Option<Task>> {
        let row = sqlx::query("SELECT * FROM tasks WHERE npc_id = $1 AND status = 'pending' ORDER BY id LIMIT 1")
            .bind(npc.to_string())
            .fetch_optional(&self.pool)
            .await
            .map_err(db_err)?;
        Ok(row.as_ref().map(task_of))
    }

    /// The NPCs with a pending task that asks them in game even off shift.
    pub async fn forced_online(&self) -> Result<HashSet<Uuid>> {
        let rows: Vec<String> =
            sqlx::query_scalar("SELECT DISTINCT npc_id FROM tasks WHERE status = 'pending' AND force_online = 1")
                .fetch_all(&self.pool)
                .await
                .map_err(db_err)?;
        Ok(rows.into_iter().filter_map(|n| n.parse().ok()).collect())
    }

    /// The NPCs with an open task.
    pub async fn with_open_tasks(&self) -> Result<HashSet<Uuid>> {
        let rows: Vec<String> =
            sqlx::query_scalar("SELECT DISTINCT npc_id FROM tasks WHERE status IN ('pending', 'running')")
                .fetch_all(&self.pool)
                .await
                .map_err(db_err)?;
        Ok(rows.into_iter().filter_map(|n| n.parse().ok()).collect())
    }

    /// `pending` → `running`; false if it was no longer pending (cancelled).
    pub async fn start_task(&self, id: i64) -> Result<bool> {
        let r =
            sqlx::query("UPDATE tasks SET status = 'running', started_at = $1 WHERE id = $2 AND status = 'pending'")
                .bind(now())
                .bind(id)
                .execute(&self.pool)
                .await
                .map_err(db_err)?;
        Ok(r.rows_affected() == 1)
    }

    /// Its outcome, unless it was cancelled meanwhile.
    pub async fn finish_task(&self, id: i64, status: &str, error: Option<&str>) -> Result<()> {
        sqlx::query(
            "UPDATE tasks SET status = $1, error = $2, finished_at = $3 WHERE id = $4 AND status IN ('pending', 'running')",
        )
        .bind(status)
        .bind(error)
        .bind(now())
        .bind(id)
        .execute(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    /// Cancel an open task; `None`: no such task of this NPC, `Some(false)`: already over.
    pub async fn cancel_task(&self, npc: Uuid, id: i64) -> Result<Option<bool>> {
        let Some(t) = self.task(id).await?.filter(|t| t.npc_id == npc) else { return Ok(None) };
        if !t.is_open() {
            return Ok(Some(false));
        }
        self.finish_task(id, "cancelled", None).await?;
        Ok(Some(true))
    }

    pub async fn workplaces(&self) -> Result<Vec<Workplace>> {
        let rows =
            sqlx::query("SELECT * FROM workplaces ORDER BY village").fetch_all(&self.pool).await.map_err(db_err)?;
        Ok(rows.iter().map(workplace_of).collect())
    }

    pub async fn workplace(&self, village: &str) -> Result<Option<Workplace>> {
        let row = sqlx::query("SELECT * FROM workplaces WHERE village = $1")
            .bind(village)
            .fetch_optional(&self.pool)
            .await
            .map_err(db_err)?;
        Ok(row.as_ref().map(workplace_of))
    }

    /// The language model as set in the studio (`llm_settings`), if it was.
    pub async fn llm_settings(&self) -> Result<Option<crate::client::llm_settings::Overrides>> {
        let doc: Option<String> = sqlx::query_scalar("SELECT doc FROM llm_settings WHERE id = 1")
            .fetch_optional(&self.pool)
            .await
            .map_err(db_err)?;
        doc.map(|d| serde_json::from_str(&d).map_err(|e| NpcError::Config(format!("kept model settings: {e}"))))
            .transpose()
    }

    /// Keep them (their keys with them: this store is the owner's, on its machine).
    pub async fn set_llm_settings(&self, o: &crate::client::llm_settings::Overrides) -> Result<()> {
        sqlx::query(
            "INSERT INTO llm_settings (id, doc, at) VALUES (1, $1, $2)
             ON CONFLICT (id) DO UPDATE SET doc = excluded.doc, at = excluded.at",
        )
        .bind(serde_json::to_string(o)?)
        .bind(now())
        .execute(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    /// Set a village's warehouse; its storekeepers move there at their next session.
    pub async fn set_workplace(
        &self,
        village: &str,
        warehouse: Uuid,
        code: Option<&str>,
        scene: Option<&str>,
        by: Option<&str>,
    ) -> Result<Workplace> {
        let mut tx = self.pool.begin().await.map_err(db_err)?;
        let row = sqlx::query(
            "INSERT INTO workplaces (village, warehouse_id, warehouse_code, scenename, updated_by, updated_at)
             VALUES ($1, $2, $3, $4, $5, $6)
             ON CONFLICT (village) DO UPDATE SET warehouse_id = excluded.warehouse_id,
               warehouse_code = excluded.warehouse_code, scenename = excluded.scenename,
               updated_by = excluded.updated_by, updated_at = excluded.updated_at
             RETURNING *",
        )
        .bind(village)
        .bind(warehouse.to_string())
        .bind(code)
        .bind(scene)
        .bind(by)
        .bind(now())
        .fetch_one(&mut *tx)
        .await
        .map_err(db_err)?;
        sqlx::query("UPDATE assignments SET depot = $1, depot_scene = $2 WHERE village = $3 AND role = 'storekeeper'")
            .bind(warehouse.to_string())
            .bind(scene)
            .bind(village)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        tx.commit().await.map_err(db_err)?;
        Ok(workplace_of(&row))
    }

    /// Back to the nearest warehouse seen; false if none was set.
    pub async fn delete_workplace(&self, village: &str) -> Result<bool> {
        let r = sqlx::query("DELETE FROM workplaces WHERE village = $1")
            .bind(village)
            .execute(&self.pool)
            .await
            .map_err(db_err)?;
        Ok(r.rows_affected() == 1)
    }

    /// How many NPCs it gave a role in each village, and how many of them are
    /// storekeepers: `village → (npcs, storekeepers)`.
    pub async fn villages(&self) -> Result<HashMap<String, (i64, i64)>> {
        let rows: Vec<(String, i64, i64)> = sqlx::query_as(
            "SELECT village, COUNT(*), SUM(CASE WHEN role = 'storekeeper' THEN 1 ELSE 0 END) FROM assignments
             WHERE village IS NOT NULL GROUP BY village",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(rows.into_iter().map(|(v, n, s)| (v, (n, s))).collect())
    }
}

impl Store {
    /// What was set by hand for each NPC over its role (`client::overrides`).
    pub async fn overrides(&self) -> Result<HashMap<Uuid, serde_json::Map<String, serde_json::Value>>> {
        let rows: Vec<(String, String)> =
            sqlx::query_as("SELECT npc_id, fields FROM overrides").fetch_all(&self.pool).await.map_err(db_err)?;
        Ok(rows.into_iter().filter_map(|(n, f)| Some((n.parse().ok()?, serde_json::from_str(&f).ok()?))).collect())
    }

    /// Keep them (empty: none).
    pub async fn set_overrides(
        &self,
        npc: Uuid,
        fields: &serde_json::Map<String, serde_json::Value>,
        by: Option<&str>,
    ) -> Result<()> {
        if fields.is_empty() {
            sqlx::query("DELETE FROM overrides WHERE npc_id = $1")
                .bind(npc.to_string())
                .execute(&self.pool)
                .await
                .map_err(db_err)?;
            return Ok(());
        }
        sqlx::query(
            "INSERT INTO overrides (npc_id, fields, updated_by, updated_at) VALUES ($1, $2, $3, $4)
             ON CONFLICT (npc_id) DO UPDATE SET fields = excluded.fields,
               updated_by = excluded.updated_by, updated_at = excluded.updated_at",
        )
        .bind(npc.to_string())
        .bind(serde_json::Value::Object(fields.clone()).to_string())
        .bind(by)
        .bind(now())
        .execute(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    /// Give an NPC a role by hand. A storekeeper slot already taken in the
    /// village is refused (409).
    pub async fn set_assignment(&self, npc: Uuid, a: &Assignment) -> Result<()> {
        let _one = self.assigning.lock().await;
        let r = sqlx::query(
            "INSERT INTO assignments (npc_id, role, village, slot, depot, depot_scene, assigned_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7)
             ON CONFLICT (npc_id) DO UPDATE SET role = excluded.role, village = excluded.village,
               slot = excluded.slot, depot = excluded.depot, depot_scene = excluded.depot_scene,
               assigned_at = excluded.assigned_at",
        )
        .bind(npc.to_string())
        .bind(&a.role)
        .bind(&a.village)
        .bind(a.slot.map(i64::from))
        .bind(&a.depot)
        .bind(&a.depot_scene)
        .bind(now())
        .execute(&self.pool)
        .await;
        match r {
            Ok(_) => Ok(()),
            Err(sqlx::Error::Database(e)) if e.is_unique_violation() => Err(NpcError::Conflict(format!(
                "storekeeper slot {} of {} is taken",
                a.slot.unwrap_or_default(),
                a.village.as_deref().unwrap_or_default()
            ))),
            Err(e) => Err(db_err(e)),
        }
    }

    /// Forget its role: it is given one again at its next session. False if it had none.
    pub async fn forget_assignment(&self, npc: Uuid) -> Result<bool> {
        let r = sqlx::query("DELETE FROM assignments WHERE npc_id = $1")
            .bind(npc.to_string())
            .execute(&self.pool)
            .await
            .map_err(db_err)?;
        Ok(r.rows_affected() == 1)
    }
}

#[cfg(test)]
mod operator_tests {
    use serde_json::json;

    use super::*;

    #[tokio::test]
    async fn tasks_are_played_in_order_and_cancelled_once() {
        let s = Store::in_memory().await.unwrap();
        let npc = Uuid::new_v4();
        let a = s.create_task(npc, "wait", &json!({ "seconds": 5 }), false, Some("admin")).await.unwrap();
        let b = s.create_task(npc, "wait", &json!({ "seconds": 6 }), true, None).await.unwrap();
        assert_eq!(s.with_open_tasks().await.unwrap(), HashSet::from([npc]));
        assert_eq!(s.forced_online().await.unwrap(), HashSet::from([npc]));
        assert_eq!(s.next_task(npc).await.unwrap().unwrap().id, a.id, "oldest first");
        assert!(s.start_task(a.id).await.unwrap());
        assert!(!s.start_task(a.id).await.unwrap(), "started once");
        s.finish_task(a.id, "done", None).await.unwrap();
        assert_eq!(s.next_task(npc).await.unwrap().unwrap().id, b.id);
        assert_eq!(s.cancel_task(npc, b.id).await.unwrap(), Some(true));
        assert_eq!(s.cancel_task(npc, b.id).await.unwrap(), Some(false), "already over");
        assert_eq!(s.cancel_task(Uuid::new_v4(), b.id).await.unwrap(), None, "another NPC's");
        s.finish_task(b.id, "done", None).await.unwrap();
        let listed = s.tasks(npc).await.unwrap();
        assert_eq!(listed.iter().map(|t| t.status.as_str()).collect::<Vec<_>>(), ["cancelled", "done"]);
        assert_eq!(listed[1].created_by.as_deref(), Some("admin"));
        assert!(s.with_open_tasks().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_running_task_fails_when_the_client_stops() {
        let dir = std::env::temp_dir().join(format!("npc-store-{}", Uuid::new_v4()));
        let path = dir.join("client.sqlite");
        let npc = Uuid::new_v4();
        let id = {
            let s = Store::open(&path).await.unwrap();
            let t = s.create_task(npc, "wait", &json!({ "seconds": 5 }), false, None).await.unwrap();
            s.start_task(t.id).await.unwrap();
            t.id
        };
        let s = Store::open(&path).await.unwrap();
        let t = s.task(id).await.unwrap().unwrap();
        assert_eq!((t.status.as_str(), t.error.as_deref()), ("failed", Some("the client stopped")));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_workplace_moves_the_village_storekeepers() {
        let s = Store::in_memory().await.unwrap();
        let keeper = s.assign(Uuid::new_v4(), Some("M0001"), 2, Some(("d1", None))).await.unwrap();
        assert_eq!(keeper.role, "storekeeper");
        s.assign(Uuid::new_v4(), Some("M0001"), 0, None).await.unwrap();
        let w = Uuid::new_v4();
        let set = s.set_workplace("M0001", w, Some("W1"), Some("depot.tscn"), Some("admin")).await.unwrap();
        assert_eq!((set.warehouse_id, set.source), (w, "manual"));
        assert_eq!(s.workplace("M0001").await.unwrap().unwrap().warehouse_code.as_deref(), Some("W1"));
        let depots: Vec<String> = sqlx::query_scalar("SELECT depot FROM assignments WHERE role = 'storekeeper'")
            .fetch_all(&s.pool)
            .await
            .unwrap();
        assert_eq!(depots, [w.to_string()]);
        assert_eq!(s.villages().await.unwrap().get("M0001"), Some(&(2, 1)));
        assert!(s.delete_workplace("M0001").await.unwrap());
        assert!(!s.delete_workplace("M0001").await.unwrap());
    }
}
