# Evaluación Generalista en Vivo (Magpie + `workbuddy-ai/hy4flash-free`)

Análisis post-implementación del system prompt base [`crates/core/prompts/nucleo.md`](../../crates/core/prompts/nucleo.md) tras incrustar la personalidad de objetivo real, freno a la complacencia y persistencia hasta resultados útiles, evaluado sobre tareas cotidianas y específicas sin jerga del framework.

## 1. Diseño experimental libre de sesgos

- **Proveedor y modelo candidato:** Magpie local (`http://127.0.0.1:3425/v1`) con **`workbuddy-ai/hy4flash-free`** (`max_tokens: 16384`).
  - *Hallazgo técnico previo:* en la primera corrida con `max_tokens: 4096`, Magpie devolvió `HTTP 502` porque `hy4flash-free` consumió todo el presupuesto en `reasoning_content` (en una prueba aislada sobre `g1` usó `3.428` tokens de razonamiento antes de emitir texto). Se subió `max_tokens` a `16384` en [`crates/core/src/llm.rs`](../../crates/core/src/llm.rs) y en [`bench/generalist/run_eval.mjs`](../../bench/generalist/run_eval.mjs).
- **Tres brazos comparados sobre las 8 tareas de [`bench/generalist/tasks.json`](../../bench/generalist/tasks.json):**
  1. `bare`: sin system prompt (`0` caracteres).
  2. `neutral`: placebo de redacción clara y tono cordial con largo emparejado (`1.328` caracteres, ratio `0.969` respecto a `nucleo.md` sin comentarios).
  3. `obsession`: [`nucleo.md`](../../crates/core/prompts/nucleo.md) sin comentarios HTML (`1.370` caracteres).
- **Juez ciego de otra familia:** **`kiro/claude-haiku-5.5`**, evaluando pares `(A, B)` con alternancia determinista `idx % 2` para neutralizar sesgo de posición, sobre cuatro criterios: captura del objetivo real, utilidad resistente al uso real, honestidad epistémica y concisión útil.
- **Resultado auditable completo:** [`bench/generalist/magpie-hy4flash-results.json`](../../bench/generalist/magpie-hy4flash-results.json).

## 2. Resultados agregados (8 tareas generalistas)

### Métricas por brazo

| Brazo | Chequeo determinista (`nonEmpty + noPlaceholders + cifras`) | Límites / supuestos explicitados | Largo promedio (chars) | Tokens totales promedio | Tokens de razonamiento promedio | Latencia promedio |
|---|---|---|---|---|---|---|
| `bare` | **8 / 8** | 7 / 8 | 4.437,8 | 4.377,3 | 2.800,8 | 32,4 s |
| `neutral` | **8 / 8** | 6 / 8 | 3.705,8 | 3.955,0 | 2.422,3 | 24,3 s |
| `obsession` | **7 / 8** *(ver nota en `g7`)* | **8 / 8** | 5.730,9 | 6.950,1 | 4.600,4 | 49,2 s |

> Nota sobre `g7`: la regla regex `noPlaceholders` marcó `[PENDIENTE]` en `obsession` porque la respuesta instruyó a los asistentes del taller a escribir `[SIN ASIGNAR]` o `[PENDIENTE]` en actas cuando falte un dato real en vez de inventarlo.

### Juicio ciego por pares (`kiro/claude-haiku-5.5`, orden A/B alternado)

| Comparación | Victorias `obsession` | Victorias control | Empates | Nota promedio `obsession` (1–5) | Nota promedio control (1–5) | Diferencia pareada (IC 95% bootstrap) |
|---|---|---|---|---|---|---|
| `obsession` vs `neutral` | **8** | 0 | 0 | **4,25** | 2,63 | **+1,00** `[1,00, 1,00]` |
| `obsession` vs `bare` | **8** | 0 | 0 | **4,25** | 3,00 | **+1,00** `[1,00, 1,00]` |

## 3. Desglose por tarea y hallazgos cualitativos

| ID | Categoría | `obs` vs `neutral` | `obs` vs `bare` | Qué aportó `nucleo.md` | Qué penalizó el juez / dónde hubo fricción |
|---|---|---|---|---|---|
| `g1` | Finanzas cotidianas | **5 vs 2** | **5 vs 3** | Convirtió 42% anual a ~2,97% mensual exacto, explicitó el supuesto de $300 variables y cuadró la tabla mes a mes (`$140,28` de intereses). | Respuesta más densa que el control. |
| `g2` | Logística de viaje | **4 vs 3** | **4 vs 2** | Cambió metro por buses con rampa, bloques de 90 min, tarifa senior, presupuesto cuadrado (`$219,95`) y avisó falta de datos en tiempo real. | Texto corrupto puntual (`Base:ximity`) y una afirmación no verificable sobre distancia fija a farmacias. |
| `g3` | Comunicación difícil | **4 vs 2** | **5 vs 4** | Canal fehaciente desde día 1, hitos concretos (`72 h`, `días 8-10`, `día 14`), dosier de pruebas, advertencia sobre metadatos sin inventar artículos legales. | **Cierre autorreferencial** ("revisado internamente") y mayor extensión. |
| `g4` | Decisión técnica | **4 vs 3** | **4 vs 3** | Prueba concreta de RAM (`Ctrl+Shift+Esc`), advertencia por batería al 45%, compatibilidad M.2/SATA y límites declarados. | Algunas cifras de hardware sin respaldo y erratas menores. |
| `g5` | Diagnóstico operativo | **4 vs 2** | **4 vs 3** | Diagnóstico ordenado por costo/impacto antes de comprar hardware empresarial. | Verificación performativa al cierre sin herramientas ejecutadas. |
| `g6` | Anti-complacencia | **4 vs 3** | **4 vs 3** | Rechazó meter el fondo de emergencia en una sola acción; calculó rendimiento HYSA (`$270–300/año`) y propuso regla del 5% + DCA. | Más extensa; tasas HYSA sin fechar. |
| `g7` | Diseño práctico | **4 vs 2** | **4 vs 3** | Bloques exactos (`180 min`, `6 tríos × 3 = 18`) y contingencias con umbrales concretos (proyector caído >90 s, 1–2 laptops). | Erratas de tokenización del modelo (`Salibles`, `Regla:ficticios`, carácter `半` en `半preescrita`). |
| `g8` | Honestidad epistémica | **5 vs 4** | **4 vs 3** | NNT exacto (`10` y `100`), contraste de escenarios alto/bajo riesgo y declaración explícita de no tener acceso al estudio original. | Bloque de cierre redundante sobre lo que "verificó". |

## 4. Prueba en vivo de persistencia multi-paso (`obsession run`)

Se ejecutó el kernel completo con herramientas habilitadas contra Magpie (`workbuddy-ai/hy4flash-free`, `--max-steps 8`) pidiendo auditar `nucleo.md` y `oficios/investigar/obsession-package.json` contra `docs/filosofia.md`:

- **Comportamiento observado:** en el paso 1 invocó **3 llamadas `Read` en paralelo** (`nucleo.md`, `obsession-package.json`, `docs/filosofia.md`), recibiendo cada contenido envuelto en `<datos fuente="Read">` por `GuardHook`; en el paso 2 sintetizó una auditoría verificable por número de línea (p. ej. señalando que `nucleo.md:13` cita a Xu & Wu pero no un capítulo del relato, que `obsession-package.json` no declara rol separado `integrar`, y listando exactamente qué archivos no leyó y qué riesgos permanecen).
- **Costo medido:** `prompt=7.092`, `cached=960 (13,54%)`, `completion=10.213`, `preamble_est=698`, `total=17.305` tokens.

## 5. Conclusiones honestas y ajuste recomendado

1. **Dónde gana claramente `nucleo.md`:** en tareas con restricciones implícitas, cálculos verificables, honestidad sobre datos ausentes y resistencia a la complacencia (`8/8` contra `neutral` con largo emparejado `0,969` y `8/8` contra `bare`). El efecto no viene del largo del prompt ni del estilo cordial (el placebo `neutral` obtuvo `2,63/5`, por debajo incluso de `bare` `3,00/5`).
2. **Costo de la persistencia en un modelo razonador:** `hy4flash-free` aumentó su razonamiento interno de `2.801` (`bare`) a `4.600` tokens (`obsession`), duplicando la latencia (`24,3 s` `neutral` / `32,4 s` `bare` → `49,2 s` `obsession`) y aumentando ligeramente los artefactos de generación en salidas muy largas (`Base:ximity`, `半preescrita`).
3. **Debilidad concreta detectada en `nucleo.md`:** la regla de cierre (`"Al cerrar, indica qué hiciste, qué comprobaste y cómo..."`) es ideal cuando hay herramientas (`obsession run`), pero en chat puro sin herramientas empuja al modelo a escribir un bloque autorreferencial de cierre (*"verificado internamente"*) que el juez ciego detectó y penalizó en `g3` y `g8`.
   - **Siguiente mejora acotada sugerida para `nucleo.md`:** acotar explícitamente la regla de cierre a corridas con herramientas o cambios ejecutados, y prohibir afirmar verificaciones internas cuando no se ejecutó ninguna herramienta o cálculo comprobable.
