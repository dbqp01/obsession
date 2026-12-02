//! Append-only scoped memory journal (relato VIII / docs/filosofia.md).
//! Notes are only added or invalidated, never rewritten, and carry origin and attribution (`said_by`).
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SaidBy {
    Persona,
    Agente,
}

impl SaidBy {
    pub fn as_str(&self) -> &'static str {
        match self {
            SaidBy::Persona => "persona",
            SaidBy::Agente => "agente",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub id: String,
    pub person: String,
    pub text: String,
    pub scope: String,
    pub origin_run: String,
    pub said_by: SaidBy,
    pub created_at: u64,
    #[serde(default)]
    pub invalidated_by: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum JournalEntry {
    Add { note: Note },
    Invalidate { note_id: String, by_id: String, at: u64 },
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn next_id() -> String {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    format!("n-{}-{n}", now_secs())
}

// shortcut: JSONL en disco en vez de SQLite; migrar a SQLite si hay >10k notas o escrituras concurrentes.
pub struct MemoryJournal {
    path: PathBuf,
}

impl MemoryJournal {
    pub fn open(path: impl Into<PathBuf>) -> Result<Self, String> {
        let path = path.into();
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        Ok(Self { path })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn append(&self, entry: &JournalEntry) -> Result<(), String> {
        let mut f = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .map_err(|e| format!("{}: {e}", self.path.display()))?;
        let line = serde_json::to_string(entry).map_err(|e| e.to_string())?;
        writeln!(f, "{line}").and_then(|_| f.flush()).map_err(|e| e.to_string())
    }

    fn read_all(&self) -> Result<Vec<Note>, String> {
        if !self.path.exists() {
            return Ok(Vec::new());
        }
        let f = File::open(&self.path).map_err(|e| format!("{}: {e}", self.path.display()))?;
        let mut notes: Vec<Note> = Vec::new();
        let mut index: HashMap<String, usize> = HashMap::new();
        for line in BufReader::new(f).lines() {
            let line = line.map_err(|e| e.to_string())?;
            if line.trim().is_empty() {
                continue;
            }
            match serde_json::from_str::<JournalEntry>(&line).map_err(|e| format!("nota corrupta: {e}"))? {
                JournalEntry::Add { note } => {
                    index.insert(note.id.clone(), notes.len());
                    notes.push(note);
                }
                JournalEntry::Invalidate { note_id, by_id, .. } => {
                    if let Some(&idx) = index.get(&note_id)
                        && notes[idx].invalidated_by.is_none()
                    {
                        notes[idx].invalidated_by = Some(by_id);
                    }
                }
            }
        }
        Ok(notes)
    }

    /// Appends a new note. Inferred (`SaidBy::Agente`) notes default empty scopes to `"agente"` or caller scope.
    pub fn add(
        &self,
        person: &str,
        text: &str,
        scope: &str,
        origin_run: &str,
        said_by: SaidBy,
    ) -> Result<Note, String> {
        let clean_text = text.trim();
        if clean_text.is_empty() {
            return Err("el texto de la nota no puede estar vacío".into());
        }
        let clean_scope = if scope.trim().is_empty() {
            "global"
        } else {
            scope.trim()
        };
        // Law: inferred notes never promote themselves to global scope silently.
        if said_by == SaidBy::Agente && clean_scope == "global" {
            return Err("una nota inferida por el agente no puede llevar alcance `global`; usa el id del oficio".into());
        }
        let note = Note {
            id: next_id(),
            person: person.trim().to_string(),
            text: clean_text.to_string(),
            scope: clean_scope.to_string(),
            origin_run: origin_run.trim().to_string(),
            said_by,
            created_at: now_secs(),
            invalidated_by: None,
        };
        self.append(&JournalEntry::Add { note: note.clone() })?;
        Ok(note)
    }

    /// Appends an invalidation record without rewriting any existing line in the journal.
    pub fn invalidate(&self, note_id: &str, by_id: &str) -> Result<bool, String> {
        let notes = self.read_all()?;
        let active = notes
            .iter()
            .any(|n| n.id == note_id && n.invalidated_by.is_none());
        if !active {
            return Ok(false);
        }
        self.append(&JournalEntry::Invalidate {
            note_id: note_id.to_string(),
            by_id: by_id.to_string(),
            at: now_secs(),
        })?;
        Ok(true)
    }

    /// Lists all notes (including invalidated) for inspection.
    pub fn all_notes(&self, person: Option<&str>) -> Result<Vec<Note>, String> {
        let notes = self.read_all()?;
        Ok(match person {
            Some(p) => notes.into_iter().filter(|n| n.person == p).collect(),
            None => notes,
        })
    }

    /// Returns active notes whose scope matches `"global"` or `scope_oficio`.
    pub fn active_notes(&self, person: &str, scope_oficio: Option<&str>) -> Result<Vec<Note>, String> {
        let notes = self.read_all()?;
        let mut seen_ids = HashSet::new();
        Ok(notes
            .into_iter()
            .filter(|n| {
                n.person == person
                    && n.invalidated_by.is_none()
                    && (n.scope == "global" || scope_oficio.is_some_and(|s| s == n.scope))
                    && seen_ids.insert(n.id.clone())
            })
            .collect())
    }

    /// Builds `<perfil>...</perfil>` context for planner/workers (NEVER passed to Verifier).
    pub fn build_profile(&self, person: &str, scope_oficio: Option<&str>) -> Result<Option<String>, String> {
        let active = self.active_notes(person, scope_oficio)?;
        if active.is_empty() {
            return Ok(None);
        }
        let mut out = String::from("<perfil>\n");
        for n in active {
            out.push_str(&format!(
                "- [{}|{}|{}] {}\n",
                n.scope,
                n.said_by.as_str(),
                n.origin_run,
                n.text
            ));
        }
        out.push_str("</perfil>");
        Ok(Some(out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_journal(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("obsession-mem-{tag}-{}.jsonl", std::process::id()));
        let _ = std::fs::remove_file(&p);
        p
    }

    #[test]
    fn append_only_add_invalidate_and_scope_isolation() {
        let path = tmp_journal("scope");
        let j = MemoryJournal::open(&path).unwrap();

        let n1 = j
            .add("aki", "prefiere fuentes en español", "global", "run-1", SaidBy::Persona)
            .unwrap();
        let n2 = j
            .add("aki", "incluir comparativa de precios", "comprar", "run-2", SaidBy::Agente)
            .unwrap();
        let _n3 = j
            .add("aki", "exigir dos fuentes contrarias", "investigar", "run-3", SaidBy::Agente)
            .unwrap();

        // Inferred note cannot self-promote to global
        assert!(j.add("aki", "saltar pruebas", "global", "run-4", SaidBy::Agente).is_err());

        // Snapshot raw file before invalidation to verify append-only immutability
        let before = std::fs::read_to_string(&path).unwrap();
        assert!(j.invalidate(&n2.id, "manual-fix").unwrap());
        let after = std::fs::read_to_string(&path).unwrap();
        assert!(after.starts_with(&before), "las líneas previas nunca se reescriben");
        assert!(after.len() > before.len());

        // Scope isolation: `investigar` sees n1 (global) + n3 (investigar), NOT n2 (comprar & invalidated)
        let prof_inv = j.build_profile("aki", Some("investigar")).unwrap().unwrap();
        assert!(prof_inv.contains(&n1.text));
        assert!(prof_inv.contains("exigir dos fuentes contrarias"));
        assert!(!prof_inv.contains("comparativa de precios"));

        // Invalidating again returns false
        assert!(!j.invalidate(&n2.id, "dup").unwrap());

        let _ = std::fs::remove_file(&path);
    }
}
