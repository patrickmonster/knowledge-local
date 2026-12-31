//! Optional project-local records. Session identifiers and binary attachments stay in the SQLite backup.
use super::*;

#[derive(Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
pub(super) struct History {
    areas: Vec<Area>,
    reviews: Vec<Review>,
    assignments: Vec<Assignment>,
    confirmations: Vec<Confirmation>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Area {
    id: String,
    name: String,
    description: String,
    assignee_label: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Review {
    document_id: String,
    revision: i64,
    outcome: String,
    reason: String,
    reviewed_at: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Assignment {
    document_id: String,
    assignee: String,
    interval_days: i64,
    next_due: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Confirmation {
    document_id: String,
    revision: i64,
    assignee: String,
    note: String,
    confirmed_at: String,
}

fn rows<T>(
    db: &Connection,
    project: &str,
    sql: &str,
    f: impl FnMut(&Row<'_>) -> rusqlite::Result<T>,
) -> Result<Vec<T>> {
    Ok(db
        .prepare(sql)?
        .query_map([project], f)?
        .collect::<rusqlite::Result<_>>()?)
}

impl History {
    pub(super) fn export(db: &Connection, project: &str, text: &PortableText) -> Result<Self> {
        let clean = |r: &Row<'_>, i: usize| r.get::<_, String>(i).map(|v| text.clean(&v));
        Ok(Self {
            areas: rows(
                db,
                project,
                "SELECT id,name,description,assignee_label FROM work_areas WHERE project_id=?1 ORDER BY id",
                |r| {
                    Ok(Area {
                        id: r.get(0)?,
                        name: clean(r, 1)?,
                        description: clean(r, 2)?,
                        assignee_label: clean(r, 3)?,
                    })
                },
            )?,
            reviews: rows(
                db,
                project,
                "SELECT document_id,r.revision,outcome,reason,reviewed_at FROM document_reviews r JOIN documents d ON d.id=r.document_id WHERE d.project_id=?1 ORDER BY document_id,r.revision",
                |r| {
                    Ok(Review {
                        document_id: r.get(0)?,
                        revision: r.get(1)?,
                        outcome: r.get(2)?,
                        reason: clean(r, 3)?,
                        reviewed_at: r.get(4)?,
                    })
                },
            )?,
            assignments: rows(
                db,
                project,
                "SELECT document_id,assignee,interval_days,next_due FROM document_rechecks r JOIN documents d ON d.id=r.document_id WHERE d.project_id=?1 ORDER BY document_id",
                |r| {
                    Ok(Assignment {
                        document_id: r.get(0)?,
                        assignee: clean(r, 1)?,
                        interval_days: r.get(2)?,
                        next_due: r.get(3)?,
                    })
                },
            )?,
            confirmations: rows(
                db,
                project,
                "SELECT document_id,r.revision,assignee,note,confirmed_at FROM document_confirmations r JOIN documents d ON d.id=r.document_id WHERE d.project_id=?1 ORDER BY r.id",
                |r| {
                    Ok(Confirmation {
                        document_id: r.get(0)?,
                        revision: r.get(1)?,
                        assignee: clean(r, 2)?,
                        note: clean(r, 3)?,
                        confirmed_at: r.get(4)?,
                    })
                },
            )?,
        })
    }

    pub(super) fn areas(
        &self,
        db: &Connection,
        project: &str,
        text: &PortableText,
    ) -> Result<BTreeMap<String, String>> {
        let mut ids = BTreeMap::new();
        for a in &self.areas {
            let name = nonempty(&a.name, "작업 영역")?;
            for s in [name, &a.description, &a.assignee_label] {
                text.check(s)?;
            }
            let key = name.to_lowercase();
            let id:String=db.query_row("SELECT id FROM work_areas WHERE project_id=?1 AND name_key=?2",params![project,key],|r|r.get(0)).optional()?.map_or_else(||{
                let id=Uuid::new_v4().to_string();
                db.execute("INSERT INTO work_areas(id,project_id,name,name_key,description,assignee_label) VALUES(?1,?2,?3,?4,?5,?6)", params![id,project,name,key,a.description,a.assignee_label])?;
                Ok::<_,rusqlite::Error>(id)
            }, Ok)?;
            ensure!(ids.insert(a.id.clone(), id).is_none(), "작업 영역 ID 중복");
        }
        Ok(ids)
    }

    pub(super) fn restore(
        &self,
        db: &Connection,
        text: &PortableText,
        ids: &BTreeMap<String, String>,
        skipped: &BTreeSet<String>,
    ) -> Result<()> {
        let document = |old: &str, rev: i64| -> Result<&String> {
            let id = ids.get(old).context("검토할 문서 누락")?;
            ensure!(db.query_row("SELECT EXISTS(SELECT 1 FROM document_versions WHERE document_id=?1 AND revision=?2)",params![id,rev],|r|r.get::<_,bool>(0))?,"문서 버전 누락");
            Ok(id)
        };
        for r in &self.reviews {
            if skipped.contains(&r.document_id) {
                continue;
            }
            text.check(&r.reason)?;
            validate_dates(&r.reviewed_at, &r.reviewed_at, None)?;
            db.execute("INSERT INTO document_reviews(document_id,revision,outcome,reason,reviewed_at) VALUES(?1,?2,?3,?4,?5)",params![document(&r.document_id,r.revision)?,r.revision,r.outcome,r.reason,r.reviewed_at])?;
        }
        for r in &self.assignments {
            if skipped.contains(&r.document_id) {
                continue;
            }
            text.check(&r.assignee)?;
            chrono::NaiveDateTime::parse_from_str(&r.next_due, "%Y-%m-%d %H:%M:%S")?;
            db.execute("INSERT INTO document_rechecks(document_id,assignee,interval_days,next_due) VALUES(?1,?2,?3,?4)",params![document(&r.document_id,1)?,r.assignee,r.interval_days,r.next_due])?;
        }
        for r in &self.confirmations {
            if skipped.contains(&r.document_id) {
                continue;
            }
            text.check(&r.assignee)?;
            text.check(&r.note)?;
            validate_dates(&r.confirmed_at, &r.confirmed_at, None)?;
            db.execute("INSERT INTO document_confirmations(document_id,revision,assignee,note,confirmed_at) VALUES(?1,?2,?3,?4,?5)",params![document(&r.document_id,r.revision)?,r.revision,r.assignee,r.note,r.confirmed_at])?;
        }
        Ok(())
    }
}
