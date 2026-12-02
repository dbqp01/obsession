# Contraste Técnico: Obsession vs Hermes Agent

Este documento contrasta la arquitectura y las garantías verificadas de **Obsession** frente a **Hermes Agent** (`NousResearch/hermes-agent`), separando lo comprobado localmente en tests de este repositorio de la evidencia externa publicada y de lo que requiere claves/servicios en vivo.

## 1. Matriz de contraste arquitectónico y de verificación

| Dimensión | Hermes Agent (literatura / arquitectura observada) | Obsession (implementado y verificado aquí) | Evidencia |
|---|---|---|---|
| **Memoria y complacencia (PASB)** | Usa archivos `MEMORY.md` / `USER.md` y FTS5 donde el agente parchea o actualiza memoria. En PASB ([arXiv 2607.10526](https://arxiv.org/html/2607.10526)), notas de sesión multiplicaron errores de complacencia en Hermes-Agent/OpenClaw (68,1 % frente a 35,6 % sin nota; 38,8 % infló autoridad). | `MemoryJournal` append-only (`notes.jsonl`), `SaidBy::{Persona, Agente}`, bloqueo de auto-promoción de notas inferidas a `global`, invalidación sin reescritura y **exclusión total de `<perfil>` en el Verificador**. | [`crates/core/src/memory.rs`](../../crates/core/src/memory.rs), [`crates/core/tests/hermes_contrast.rs`](../../crates/core/tests/hermes_contrast.rs) (`pillar_1_anti_sycophancy_and_scoped_memory_vs_hermes`) |
| **Verificación de fuentes** | Búsqueda web/browser integrada en el mismo agente que redacta. | Recomprobación determinista en código (`recheck: contains`) sobre la URL reabierta + Verificador de otra familia de modelo (`assert_verifier_independent`) + separación de `Blocked` vs `Failed`. | [`crates/core/src/item.rs`](../../crates/core/src/item.rs), [`crates/core/src/run.rs`](../../crates/core/src/run.rs) (`pillar_3_real_investigar_package_e2e_and_recheck_separation`) |
| **Horizonte largo y recuperación** | Bucle autónomo continuo con skills procedurales y recall FTS5. | Contrato congelado con hash FNV-1a, ejecución en olas DAG, `RunCheckpoint` atómico (`resume_oficio`), guarda de Ira al 3er reintento idéntico y compactación de salidas antiguas manteniendo prefijo KV-cache estático. | [`crates/core/src/kernel.rs`](../../crates/core/src/kernel.rs), [`crates/core/src/run.rs`](../../crates/core/src/run.rs) (`pillar_2_long_horizon_dag_checkpoint_resume_ira_and_compaction`) |
| **Evaluación sin sobreajuste** | `hermes-agent-self-evolution` optimiza skills/prompts con DSPy/GEPA (sin evaluación publicada al 2026-11). | Banco de 3 brazos (`bare`, `neutral`, `oficio`), `pass^k`, intervalo bootstrap pareado, juez ciego de otra familia con orden A/B alternado, tareas `search` vs `held_out` disjuntas por tema y rechazo por huella SHA-256 (`compare_reports`). | [`crates/core/src/bench.rs`](../../crates/core/src/bench.rs) (`pillar_4_and_5_three_arm_bench_and_philosophy_guards`) |
| **Extracción web multicapa** | Browser/fetch estándar. | 9 capas sin evasión anti-bot: YouTube, arXiv HTML5/PDF, GitHub raw, documentos Office/EPUB/PDF (MarkItDown), APIs académicas (Europe PMC, Unpaywall, OpenAlex, Semantic Scholar), HTML + JSON-LD + `__NEXT_DATA__`/`__NUXT__`, Obscura sin stealth, Jina opcional y Wayback Machine. | [`oficios/investigar/mcp/open/index.mjs`](../../oficios/investigar/mcp/open/index.mjs), [`oficios/investigar/mcp/test/open.test.mjs`](../../oficios/investigar/mcp/test/open.test.mjs) |

## 2. Alcance honesto de la verificación local

- **Verificado en código y tests en esta sesión** (con backends LLM simulados y mocks de red/DNS en tests unitarios e integración):
  - `cargo test --workspace` (todos los tests de `obsession-core`, `hermes_contrast` y `obsession` CLI, incluyendo la puerta de neutralidad `core_contains_no_domain_terms`).
  - `node --test test/open.test.mjs` en `oficios/investigar/mcp/` (9/9 pruebas de capas de extracción, guardas SSRF, hidratación, Semantic Scholar y caché en disco).
  - `obsession oficio list` cargando el paquete completo `oficios/investigar`.
- **No ejecutado en esta sesión (requiere entorno externo en vivo)**:
  - Corrida real contra APIs LLM (`OBSESSION_KEY_*` / Magpie local) y proveedor de búsqueda en vivo (`SEARXNG_URL` o `TAVILY_API_KEY`) porque no hay claves ni instancia SearXNG configuradas en este entorno.
  - Corrida comparativa en vivo lado a lado de `obsession bench --oficio investigar --set held_out` contra una instancia instalada de `hermes-agent`.
