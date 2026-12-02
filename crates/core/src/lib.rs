//! Obsession core: domain-neutral, Claude Code-compatible harness kernel.
pub mod bench;
pub mod guards;
pub mod hooks;
pub mod item;
pub mod kernel;
pub mod ledger;
pub mod llm;
pub mod mcp;
pub mod memory;
pub mod oficio;
pub mod providers;
pub mod run;
pub mod tools;

/// Base system prompt for the kernel (HTML comments are stripped before sending to models).
pub const NUCLEO_PROMPT: &str = include_str!("../prompts/nucleo.md");

#[cfg(test)]
mod neutrality_tests {
    use std::path::Path;

    fn collect_files(dir: &Path, exts: &[&str], out: &mut Vec<std::path::PathBuf>) {
        let entries = std::fs::read_dir(dir).unwrap_or_else(|e| panic!("no se pudo leer {}: {e}", dir.display()));
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|t| t.is_symlink()) {
                continue;
            }
            let p = entry.path();
            if p.is_dir() {
                collect_files(&p, exts, out);
            } else if p.extension().and_then(|e| e.to_str()).is_some_and(|e| exts.contains(&e)) {
                out.push(p);
            }
        }
    }

    /// Requirement 1.2 gate: `crates/core/src/**` and `crates/core/prompts/**` must never contain domain terms.
    #[test]
    fn core_contains_no_domain_terms() {
        let forbidden = [
            concat!("price_", "pen"),
            concat!("so", "les"),
            concat!("S", "/"),
            concat!("tien", "da"),
            concat!("sto", "re"),
            concat!("neg", "oti"),
            concat!("Li", "ma"),
            concat!("Cus", "co"),
        ];
        let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut src_files = Vec::new();
        let mut prompt_files = Vec::new();
        collect_files(&manifest_dir.join("src"), &["rs"], &mut src_files);
        collect_files(&manifest_dir.join("prompts"), &["md"], &mut prompt_files);
        assert!(!src_files.is_empty(), "no se encontraron archivos .rs en crates/core/src");
        assert!(!prompt_files.is_empty(), "no se encontraron prompts en crates/core/prompts");

        let mut violations = Vec::new();
        for path in src_files.into_iter().chain(prompt_files) {
            let text = std::fs::read_to_string(&path).unwrap();
            for term in forbidden {
                if text.contains(term) {
                    violations.push(format!("{}: contiene `{term}`", path.display()));
                }
            }
        }
        assert!(violations.is_empty(), "núcleo contaminado:\n{}", violations.join("\n"));
    }
}
