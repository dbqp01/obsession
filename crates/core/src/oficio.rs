//! Strict package & `oficio` manifest loader (Requirement 2).
//! Rejects unknown fields, path traversal outside the package folder, missing files, and id collisions.
use crate::item::RecheckRule;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OficioPrompts {
    pub planner: String,
    pub integrar: Option<String>,
    pub verifier: String,
    pub judge: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OficioRoles {
    pub worker: String,
    pub planner: Option<String>,
    pub judge: String,
    pub verifier: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DesignCheck {
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OficioTasks {
    pub search: String,
    pub held_out: String,
    pub checks: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OficioArms {
    pub neutral: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OficioBlock {
    pub id: String,
    pub prompts: OficioPrompts,
    #[serde(default)]
    pub item_attrs: Vec<String>,
    #[serde(default)]
    pub recheck: Vec<RecheckRule>,
    pub verdict_schema: Option<String>,
    pub roles: OficioRoles,
    #[serde(default = "default_max_rounds")]
    pub max_rounds: usize,
    pub design_check: Option<DesignCheck>,
    pub tasks: Option<OficioTasks>,
    pub arms: Option<OficioArms>,
}

fn default_max_rounds() -> usize {
    3
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackageManifest {
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub experts: Vec<String>,
    #[serde(default)]
    pub skills: Vec<String>,
    #[serde(default)]
    pub mcp_servers: HashMap<String, Value>,
    pub oficio: Option<OficioBlock>,
}

/// Validated, loaded oficio ready to run.
#[derive(Debug, Clone)]
pub struct LoadedOficio {
    pub root: PathBuf,
    pub manifest: PackageManifest,
    pub spec: OficioBlock,
}

impl LoadedOficio {
    pub fn read_rel(&self, rel: &str) -> Result<String, String> {
        let p = resolve_inside(&self.root, rel)?;
        std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))
    }

    pub fn worker_model(&self) -> &str {
        &self.spec.roles.worker
    }

    pub fn planner_model(&self) -> &str {
        self.spec.roles.planner.as_deref().unwrap_or(&self.spec.roles.judge)
    }

    pub fn verifier_model(&self) -> &str {
        self.spec.roles.verifier.as_deref().unwrap_or(&self.spec.roles.judge)
    }
}

/// Validates that `rel` is a relative path strictly inside `root` (even after resolving symlinks) and exists.
pub fn resolve_inside(root: &Path, rel: &str) -> Result<PathBuf, String> {
    crate::guards::resolve_inside(root, rel, true)
}

/// Loads one `obsession-package.json` from `dir`, validating all declared paths inside `dir`.
pub fn load_package(dir: &Path) -> Result<PackageManifest, String> {
    let manifest_path = dir.join("obsession-package.json");
    let raw = std::fs::read_to_string(&manifest_path)
        .map_err(|e| format!("{}: {e}", manifest_path.display()))?;
    let manifest: PackageManifest =
        serde_json::from_str(&raw).map_err(|e| format!("{}: {e}", manifest_path.display()))?;

    for rel in &manifest.experts {
        resolve_inside(dir, rel)?;
    }
    for rel in &manifest.skills {
        resolve_inside(dir, rel)?;
    }
    if let Some(of) = &manifest.oficio {
        if of.id.is_empty() || !of.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
            return Err(format!("`oficio.id` inválido: `{}`", of.id));
        }
        resolve_inside(dir, &of.prompts.planner)?;
        if let Some(i) = &of.prompts.integrar {
            resolve_inside(dir, i)?;
        }
        resolve_inside(dir, &of.prompts.verifier)?;
        if let Some(j) = &of.prompts.judge {
            resolve_inside(dir, j)?;
        }
        if let Some(s) = &of.verdict_schema {
            resolve_inside(dir, s)?;
        }
        if let Some(t) = &of.tasks {
            resolve_inside(dir, &t.search)?;
            resolve_inside(dir, &t.held_out)?;
            if let Some(c) = &t.checks {
                resolve_inside(dir, c)?;
            }
        }
        if let Some(a) = &of.arms {
            resolve_inside(dir, &a.neutral)?;
        }
    }
    Ok(manifest)
}

/// Scans `oficios_dir` for packages declaring an `oficio` block, rejecting duplicate `oficio.id`.
pub fn load_all(oficios_dir: &Path) -> Result<HashMap<String, LoadedOficio>, String> {
    let mut out: HashMap<String, LoadedOficio> = HashMap::new();
    let entries = match std::fs::read_dir(oficios_dir) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(out),
        Err(e) => return Err(format!("{}: {e}", oficios_dir.display())),
    };
    for entry in entries.flatten() {
        let dir = entry.path();
        if !dir.is_dir() || !dir.join("obsession-package.json").exists() {
            continue;
        }
        let manifest = load_package(&dir)?;
        if let Some(spec) = manifest.oficio.clone() {
            if out.contains_key(&spec.id) {
                return Err(format!("choque de oficio.id: `{}` ya fue declarado por otro paquete", spec.id));
            }
            out.insert(spec.id.clone(), LoadedOficio { root: dir, manifest, spec });
        }
    }
    Ok(out)
}

/// Looks up one oficio by id, listing loaded ids on error (Requirement 2.5).
pub fn find<'a>(catalog: &'a HashMap<String, LoadedOficio>, id: &str) -> Result<&'a LoadedOficio, String> {
    catalog.get(id).ok_or_else(|| {
        let mut names: Vec<&str> = catalog.keys().map(String::as_str).collect();
        names.sort();
        format!("oficio desconocido `{id}`; cargados: [{}]", names.join(", "))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_tmp(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("obsession-oficio-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn loads_valid_oficio_and_rejects_unknown_keys_and_traversal() {
        let root = mk_tmp("valid");
        std::fs::create_dir_all(root.join("prompts")).unwrap();
        std::fs::write(root.join("prompts/planner.md"), "plan").unwrap();
        std::fs::write(root.join("prompts/verifier.md"), "verify").unwrap();
        std::fs::write(
            root.join("obsession-package.json"),
            r#"{
                "name": "demo",
                "version": "0.1.0",
                "oficio": {
                    "id": "demo",
                    "prompts": { "planner": "prompts/planner.md", "verifier": "prompts/verifier.md" },
                    "recheck": [{ "kind": "contains", "attr": "quote", "check_field": "text" }],
                    "roles": { "worker": "haiku", "judge": "opus", "verifier": "gemini" }
                }
            }"#,
        )
        .unwrap();

        let m = load_package(&root).unwrap();
        assert_eq!(m.oficio.as_ref().unwrap().max_rounds, 3);

        // Unknown key at root of PackageManifest -> error
        std::fs::write(
            root.join("obsession-package.json"),
            r#"{
                "name": "demo",
                "version": "0.1.0",
                "root_typo": true
            }"#,
        )
        .unwrap();
        assert!(load_package(&root).unwrap_err().contains("root_typo"));

        // Unknown key inside oficio -> error
        std::fs::write(
            root.join("obsession-package.json"),
            r#"{
                "name": "demo",
                "version": "0.1.0",
                "oficio": {
                    "id": "demo",
                    "extra_clave": 1,
                    "prompts": { "planner": "prompts/planner.md", "verifier": "prompts/verifier.md" },
                    "roles": { "worker": "haiku", "judge": "opus" }
                }
            }"#,
        )
        .unwrap();
        assert!(load_package(&root).unwrap_err().contains("extra_clave"));

        // Path traversal -> error
        std::fs::write(
            root.join("obsession-package.json"),
            r#"{
                "name": "demo",
                "version": "0.1.0",
                "oficio": {
                    "id": "demo",
                    "prompts": { "planner": "../escape.md", "verifier": "prompts/verifier.md" },
                    "roles": { "worker": "haiku", "judge": "opus" }
                }
            }"#,
        )
        .unwrap();
        assert!(load_package(&root).unwrap_err().contains("escape.md"));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn loads_package_without_oficio_and_detects_id_collision() {
        let root = mk_tmp("collision");
        for name in ["a", "b"] {
            let d = root.join(name);
            std::fs::create_dir_all(d.join("prompts")).unwrap();
            std::fs::write(d.join("prompts/p.md"), "p").unwrap();
            std::fs::write(d.join("prompts/v.md"), "v").unwrap();
            std::fs::write(
                d.join("obsession-package.json"),
                r#"{
                    "name": "pkg",
                    "version": "0.1.0",
                    "oficio": {
                        "id": "dup",
                        "prompts": { "planner": "prompts/p.md", "verifier": "prompts/v.md" },
                        "roles": { "worker": "haiku", "judge": "opus" }
                    }
                }"#,
            )
            .unwrap();
        }
        assert!(load_all(&root).unwrap_err().contains("choque de oficio.id"));
        let _ = std::fs::remove_dir_all(&root);
    }
}
