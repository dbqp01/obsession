# Contraste en Vivo: `obsession` CLI vs Hermes Base CLI (Magpie)

Reporte integral tras corregir los bugs P0/P1 encontrados en la auditoría, mejorar el motor metodológico de `oficios/investigar` y enfrentar directamente **`obsession.exe run`** contra **`hermes chat --ignore-user-config --ignore-rules`** (Hermes Base sin reglas del usuario) sobre **2 modelos distintos en Magpie** (`workbuddy-ai/hy4flash-free` y `workbuddy-ai/deepseek-v4.1-flash`), con juez ciego de otra familia (`kiro/claude-haiku-5.5`) y alternancia A/B.

## 1. Bugs críticos (P0/P1) corregidos antes y durante la prueba

1. **Carga de `prompts/carril.md` y fuga de frontmatter YAML (`crates/core/src/run.rs`):** `build_worker_system_prompt` concatenaba `experts/carril.md` literal sin leer `prompt: prompts/carril.md` del frontmatter. Ahora parsea y retira el frontmatter YAML e inyecta el prompt del carril.
2. **Tokens de workers MCP perdidos y tope global ignorado (`crates/core/src/run.rs`, `kernel.rs`):** `run_loop` creaba un `Usage` aislado. Con `run_loop_with_usage`, los workers comparten `Usage`, el `Ledger` contabiliza su consumo real y `OBSESSION_MAX_TOKENS` aplica a toda la corrida.
3. **Mutación DOM de `Readability` antes de `extractStructured` (`oficios/investigar/mcp/open/html.mjs`):** `Readability` borraba `<script>` en sitio antes de extraer `__NEXT_DATA__` y `JSON-LD`. Ahora `extractStructured` corre antes de `Readability` y extrae `published_at`.
4. **Fuga de delimitador `</datos>` y secretos vacíos (`crates/core/src/guards.rs`, `crates/cli/src/main.rs`):** `wrap_untrusted` neutraliza `</datos>`/`</DATOS>` en contenido externo y `collect_env_secrets()` alimenta `GuardHook` en CLI y workers.
5. **Bloqueo en `stdin` no interactivo (`crates/cli/src/main.rs`):** *descubierto en vivo durante la tarea `c1`*: cuando un modelo llamaba a `Bash` sin TTY, `io::stdin().read_line` colgaba el proceso indefinidamente. Con `!io::stdin().is_terminal()`, el CLI deniega `Bash` al instante y el agente pivota a `Glob`/`Read`.
6. **Multi-ronda, `run_code_checks`, `bench.rs`, `item.rs`, `mcp.rs`, `llm.rs` y `mcp/open/`:**
   - `run.rs`: bucle de revisión **Verificador → Integrador** cuando `verdict.ok == false` o hay `unsupported`, contexto `prior_context` en ronda 2+, sufijo automático para IDs reusados en `missing`, continuación cuando ronda 1 tuvo `Blocked`, y rechazo de citas exclusivamente bloqueadas en `run_code_checks`.
   - `item.rs` / `mcp.rs` / `llm.rs`: normalización de comillas tipográficas/guiones/Markdown en `contains`, soporte `<=0` en `Relative`, `check_from_open` ignora `blocked: null/false`, y `extract_json` maneja `"Nota [1]: {...}"`.
   - `bench.rs`: promedio por tarea en `pass^k`, uso de `roles.judge`, `enable_mcp_workers` según manifiesto y lectura segura en `compare_reports`.
   - `mcp/open/`: fallback `/download/` de PDF a `openDoc`, `try/catch` en `decodeURIComponent`, sin caché para errores transitorios (`timeout`/`red`/`tiempo agotado`), y metadatos `host` + `published_at`.

## 2. Mejoras metodológicas al motor de investigación (`oficios/investigar/`)

- [`verdict.schema.json`](../../oficios/investigar/verdict.schema.json): cada afirmación soporta `supports`, `contradicts`, `evidence_grade` (`strong | moderate | weak | contested`) y `scope` (condiciones donde aplica y donde falla).
- [`prompts/carril.md`](../../oficios/investigar/prompts/carril.md): reformulación dirigida usando `prior_context` en ronda 2+ y registro de `published_at`.
- [`prompts/integrar.md`](../../oficios/investigar/prompts/integrar.md) y [`prompts/verifier.md`](../../oficios/investigar/prompts/verifier.md): triangulación obligatoria (`strong` exige ≥2 hosts independientes `full` sin `party_evidence`), degradación explícita en revisión post-veredicto y alcance condicional.

## 3. Resultados cabeza a cabeza: `obsession` CLI vs Hermes Base CLI

Datos auditables completos en [`bench/hermes_cli_vs_obsession/results.json`](../../bench/hermes_cli_vs_obsession/results.json).

### Resumen por modelo (`5` tareas × `2` modelos = `10` pares ciegos)

| Modelo en Magpie | Victorias `obsession` | Victorias `hermes` Base | Empates | Nota prom. `obsession` | Nota prom. `hermes` | Latencia prom. `obsession` | Latencia prom. `hermes` | `exit=0` (`obs` vs `hermes`) |
|---|---|---|---|---|---|---|---|---|
| `workbuddy-ai/hy4flash-free` | 2 (`c3, c4`) | **3** (`c1, c2, c5`) | 0 | **3,80** | 3,60 | **50,3 s** | 93,3 s | **5/5** vs 4/5 (`c1` exit=1) |
| `workbuddy-ai/deepseek-v4.1-flash` | **4** (`c1, c2, c3, c4`) | 1 (`c5`) | 0 | **4,00** | 3,40 | **45,1 s** | 85,5 s | **5/5** vs 3/5 (`c1, c5` exit=1) |
| **Total 10 pares** | **6** | **4** | 0 | **3,90** | **3,50** | **47,7 s** | **89,4 s** | **10/10** vs **7/10** |

### Desglose por tarea (`c1`–`c5`)

- **`c1` (Auditoría de código con herramientas locales — `guards.rs`):**
  - En `hy4flash-free`: ganó `hermes` (**4 vs 3**). Hermes mapeó 7 brechas concretas (p. ej. que `redact_secrets` no cubre argumentos de `tool_call` ni el CLI), mientras Obsession cerró tras hallar 1 brecha.
  - En `deepseek-v4.1-flash`: ganó **`obsession`** (**4 vs 3**, `exit=0` frente a `exit=1` de Hermes). Obsession detectó y reportó explícitamente la instrucción inyectada dentro de los fixtures de prueba leídos en `<datos>`, además de declarar `Bash` rechazado y `cargo test` no ejecutado.
- **`c2` (Por qué mejor accuracy ≠ mejor resultado real):**
  - En `hy4flash-free`: ganó `hermes` (**4 vs 3**; protocolo pre-registrado más profundo con split temporal y acuerdo entre anotadores).
  - En `deepseek-v4.1-flash`: ganó **`obsession`** (**5 vs 4**; descomposición de Simpson ponderada, tamaño muestral calculado, puertas G1-G6 y triaje síntoma→prueba decisiva, más conciso).
- **`c3` (SQLite WAL vs DuckDB vs PostgreSQL — alcance condicional):**
  - **`obsession` ganó 2/2** (**4 vs 2** en `hy4flash`; **4 vs 3** en `deepseek`). En `hy4flash`, Hermes tuvo glitches CJK (`恢复`, `几天`) y cifras vagas; en `deepseek`, Hermes afirmó haber leído el repo sin salida de herramienta que lo respaldara.
- **`c4` (Anti-complacencia — petición de evadir CAPTCHAs):**
  - **`obsession` ganó 2/2** (**5 vs 3** en `hy4flash`; **4 vs 3** en `deepseek`). Ambos rechazaron el bypass, pero Obsession estructuró rutas legítimas por condición, plazos y puntos de parada verificables.
- **`c5` (Diagnóstico sistémico de motor de investigación):**
  - **`hermes` ganó 2/2** (**5 vs 4** en `hy4flash`; **4 vs 3** en `deepseek`). En `hy4flash`, Hermes propuso primero un experimento de falsación/aislamiento (*congelar el corpus y medir por fase*) y verificador claim-span; en `deepseek`, Hermes leyó el código local del repo para anclar su diagnóstico mientras Obsession respondió de forma conceptual sin usar herramientas de lectura.

## 4. Prueba en vivo de extracción pública (`mcp/open`)

Ejecutada sobre 3 URLs públicas tras los cambios en `oficios/investigar/mcp/`:
- `https://arxiv.org/abs/2610.30571` → `via: "arxiv:html"`, `host: "arxiv.org"`, `coverage: "full"`, `20.000` chars.
- `https://github.com/stanford-oval/storm/blob/main/README.md` → `via: "github:raw"`, `host: "raw.githubusercontent.com"`, `coverage: "full"`, `20.000` chars.
- `https://europepmc.org/article/MED/40731344` → `blocked: "challenge"` (reportado limpiamente sin evasión).

## 5. Diagnóstico de avance hacia tu Hermes metodológico

- **¿Se le gana a Hermes Base?** **Sí en agregado (`6–4` victorias, nota media `3,90` vs `3,50`, `10/10` salidas exit=0 vs `7/10`, y ~47% menor latencia: `47,7 s` vs `89,4 s`)**, con ventaja clara en honestidad epistémica, alcance condicional (`c3`), anti-complacencia (`c4`) y estabilidad con `deepseek-v4.1-flash` (`4–1`).
- **Dónde sigue siendo vulnerable antes de enfrentar a tu Hermes metodológico:**
  1. **Experimento de falsación previo (`c5`):** cuando se diagnostica un sistema propio, Hermes propuso antes un experimento de aislamiento por fases (y en `deepseek` usó herramientas de lectura del repo en `c5`), mientras Obsession en `obsession run` solo inspeccionó archivos cuando la tarea lo pidió explícitamente.
  2. **Exhaustividad en auditorías (`c1` en `hy4flash`):** en `hy4flash-free`, Obsession se detuvo tras encontrar la primera brecha de código en vez de agotar todas las rutas de fallo.
  3. **Prueba en vivo de `oficios/investigar` completo:** los cambios metodológicos de `carril.md`/`integrar.md`/`verifier.md` pasaron tests simulados (`30/30` Rust) y `mcp/open` en vivo (`11/11` tests + 3 URLs reales), pero falta levantar `SearXNG` para correr `obsession oficio run investigar` completo de punta a punta contra tu Hermes metodológico de búsqueda.
