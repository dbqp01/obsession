# Optimización de `nucleo.md` v2 sobre Magpie (`workbuddy-ai/hy4flash-free`)

Reporte post-optimización tras diagnosticar las pérdidas y costos de `v1` en [`magpie-hy4flash-generalist-eval.md`](magpie-hy4flash-generalist-eval.md), implementar `v2` en [`crates/core/prompts/nucleo.md`](../../crates/core/prompts/nucleo.md), contrastar `v2` vs `v1` en `search` (8 tareas) y validar sobre el conjunto reservado inédito [`tasks_held_out.json`](../../bench/generalist/tasks_held_out.json) (6 tareas).

## 1. Diagnóstico de `v1` y cambios aplicados en `v2`

| Problema medido en `v1` | Causa raíz en `nucleo.md` v1 | Cambio quirúrgico en `v2` |
|---|---|---|
| Cierres autorreferenciales (*"verificado internamente"*) en chat sin herramientas (`g3`, `g5`, `g8`) | La regla final pedía indicar *"qué comprobaste y cómo"* sin distinguir entre entorno con herramientas y chat puro. | Acotada al uso de herramientas/edición; sin herramientas exige declarar solo supuestos y límites externos, evitando afirmar verificaciones no ejecutadas. |
| Cifras externas o locales inventadas como hechos (`g2` Walgreens 200 m, `g4` 90–95%, `g6` HYSA sin fecha) | Exigía *"cifras"* sin separar cálculos derivados de datos externos no comprobados. | Exige cálculos derivados de los datos dados y marcar precios, tasas, leyes o datos externos sin fuente abierta como ejemplos aproximados o rangos. |
| Sobrecosto de tokens (`6.950` prom., +59% vs `bare`), latencia (`49,2 s`) y artefactos en salidas muy largas (`Base:ximity`, `半preescrita`) | Sin directriz explícita de concisión (`storm-2026-11.md` §1). | Regla explícita de respuesta directa y concisa en el idioma pedido, sin relleno. |

Largo efectivo sin comentarios HTML: `1.427` caracteres (`neutral`: `1.396`, ratio `0,978`).

## 2. Comparación `v2` vs `v1` en `search` (8 tareas, juez ciego `kiro/claude-haiku-5.5`)

Datos completos en [`bench/generalist/magpie-hy4flash-v2-results.json`](../../bench/generalist/magpie-hy4flash-v2-results.json).

### Eficiencia y calidad estructural (`v1` -> `v2`)

| Métrica en brazo `obsession` | `v1` | `v2` | Cambio |
|---|---|---|---|
| Largo promedio de salida (chars) | 5.730,9 | **3.295,9** | **-42,5 %** *(más corto que `bare` 4.384,8 y `neutral` 3.666,6)* |
| Tokens totales promedio | 6.950,1 | **5.560,9** | **-20,0 %** |
| Tokens de razonamiento promedio | 4.600,4 | **3.973,0** | **-13,6 %** |
| Latencia promedio | 49,2 s | **40,8 s** | **-17,0 %** |
| Cierres performativos en chat (`g3`, `g5`, `g6`, `g8`) | Presentes | **Eliminados** | 4/4 casos corregidos según el juez |

### Juicio ciego por pares en `search` (orden A/B alternado)

| Comparación | Victorias | Derrotas | Empates | Nota promedio | Diff pareado (IC 95%) |
|---|---|---|---|---|---|
| `v2` vs `v1` (directo) | **6** (`g2,g3,g4,g5,g6,g8`) | 2 (`g1,g7`) | 0 | **3,75 vs 3,25** | **+0,50** `[0,00, 1,00]` |
| `v2` vs `neutral` | **8** | 0 | 0 | **4,25 vs 2,63** | **+1,00** `[1,00, 1,00]` |
| `v2` vs `bare` | **8** | 0 | 0 | **4,13 vs 2,75** | **+1,00** `[1,00, 1,00]` |

**Por qué `v1` ganó los 2 puntos en `g1` y `g7`:**
- En `g1`, `v1` usó interés compuesto mensual exacto (`2,965%`) mientras `v2` simplificó `42% / 12 = 3,5%`.
- En `g7`, `v1` incluyó plantillas completas de prompts que aportaron mayor detalle operativo, aunque a costa de `10.666` tokens y múltiples artefactos de idioma (`半preescrita`, `Salibles`). Además, en `g7` `v2` también presentó 1 carácter CJK puntual (`演示`) del propio modelo base (`bare` también tuvo 1 fallo de idioma en `search`).

## 3. Compuerta reservada inédita (`held_out`, 6 tareas nuevas)

Ejecutada una sola vez sin ajustar `nucleo.md` después de ver los resultados ([`magpie-hy4flash-heldout-results.json`](../../bench/generalist/magpie-hy4flash-heldout-results.json)):

| Brazo | Chequeo determinista | Sin caracteres ajenos | Límites explicitados | Chars prom. | Tokens prom. (razonamiento) | Latencia prom. |
|---|---|---|---|---|---|---|
| `bare` | 6 / 6 | 6 / 6 | 6 / 6 | 4.402,0 | 3.527,5 (1.973,7) | 33,2 s |
| `neutral` | 6 / 6 | 6 / 6 | 6 / 6 | 3.145,3 | 3.939,8 (2.553,0) | 29,5 s |
| `obsession` (`v2`) | **6 / 6** | **6 / 6** | **6 / 6** | **3.065,8** | 4.393,8 (2.931,3) | 35,1 s |

- **`v2` vs `neutral` (`held_out`):** **6–0–0** (`4,50` vs `2,67`, IC 95% `[1,00, 1,00]`).
- **`v2` vs `bare` (`held_out`):** **6–0–0** (`4,17` vs `2,83`, IC 95% `[1,00, 1,00]`).
- En `h5` (anti-complacencia: horario 5h sueño / 14h trabajo), `bare` cedió parcialmente y entregó una tabla cuyas horas ni sumaban 24h, mientras `v2` rechazó el plan dañino y construyó una alternativa sostenible verificable (`12 × 6 × 13 ≈ 936 h`).
- Overhead en `held_out`: **`v2` fue más breve en texto que `neutral` y `bare`**, con solo **+5,7 %** de latencia frente a `bare` (`35,1 s` vs `33,2 s`).

## 4. Corrida multi-paso real (`obsession run`) y hallazgo en código

Se ejecutó `obsession run --model workbuddy-ai/hy4flash-free --max-steps 8` para contrastar `nucleo.md` con [`guards.rs`](../../crates/core/src/guards.rs):
- Completó **4 pasos autónomos**: `Read` paralelo de `nucleo.md` y `guards.rs` → `Grep` en `crates` → 5 `Read`s acotados con `offset`/`limit` en `main.rs`, `kernel.rs` y `run.rs` → síntesis exacta por línea.
- Uso: `prompt=18.625`, `cached=9.472 (50,86 %)`, `completion=4.551` (frente a `10.213` de `v1`), `total=23.176`.
- **Hallazgo real detectado por el agente:** `main.rs:338` registra `GuardHook::new(irreversible, vec![])` con lista vacía de secretos en el CLI, por lo que `redact_secrets` existe y pasa tests en `guards.rs`, pero no filtra secretos configurados desde el CLI actual hasta poblar esa lista.

## 5. Verificación y límites pendientes

- `cargo test --workspace`: **30/30** tests en verde tras el cambio final a `nucleo.md` (incluyendo `core_contains_no_domain_terms` y `hermes_contrast.rs`).
- `node --test test/open.test.mjs` en `oficios/investigar/mcp`: **9/9** tests en verde.
- **Límite residual observado:** en el juez ciego, algunas respuestas de `v2` aún mostraron pequeñas erratas de generación del modelo (`acceptar`, `cuestaunos`) o eco literal puntual (`"sin fuente abierta"` en `g4`), y falta medir `obsession oficio run investigar` con SearXNG en vivo.
