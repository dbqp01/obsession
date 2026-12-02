# Orquestación Long-Horizon en Agentes de IA: Patrones de Orchestra y su Encaje en Obsession

Este documento sintetiza patrones observados en sistemas de orquestación long-horizon (como Orchestra Runtime y planos de control multiagente en producción) y cómo se incrustaron de forma verificable en el núcleo neutral de Obsession (`crates/core`).

## 1. Casos de uso y éxito en orquestación long-horizon

En producción, los agentes autónomos de horizonte largo superan el chat de pocos turnos cuando combinan bucle de control cerrado, aislamiento, estado persistente y guardas deterministas:

1. **Ingeniería de pipelines de datos y analítica (ELT / dbt / almacenes)**:
   - Un agente en bucle de control planifica subtareas, ejecuta transformaciones en sandbox, corre pruebas sobre los modelos resultantes y se autocorrige ante fallos de esquema o SQL, reduciendo ciclos manuales de depuración y revisión de PRs mediante agentes asíncronos.
2. **Conciliación financiera y auditoría de cumplimiento**:
   - Un orquestador coordina subagentes especializados (lectura documental, clasificación normativa y detección de brechas) con pista de auditoría inmutable, pasando de muestreo parcial a verificación continua con escalamiento humano solo en discrepancias críticas.
3. **Operaciones comerciales y enriquecimiento multicanal**:
   - Pipelines asíncronos extraen señales públicas, puntúan intención con enrutamiento por costo (modelos ligeros para volumen, frontier para síntesis/juicio) y actualizan registros sin sobrecargar la ventana de contexto ni disparar costos de inferencia.
4. **Remediación automatizada de código y deuda técnica**:
   - Grafos de dependencias y contexto persistente permiten actualizar dependencias o corregir fallos en ramas aisladas, validando con suites de tests deterministas antes de presentar el cambio.

## 2. Cómo Obsession incrusta estos patrones en código (`crates/core`)

| Patrón long-horizon (Orchestra / producción) | Implementación en Obsession | Dónde vive |
|---|---|---|
| **Contrato congelado antes de ejecutar** | `Contract` con `done_when` sellado por hash FNV-1a (`freeze_hash` / `assert_frozen`); cualquier mutación aborta la corrida. | [`guards.rs`](../../crates/core/src/guards.rs), [`run.rs`](../../crates/core/src/run.rs) |
| **Ejecución por olas DAG y recuperación ante caídas** | `depends_on` particionado en olas paralelas, con `RunCheckpoint` atómico (`checkpoint.json`) por ola/ronda y reanudación segura (`resume_oficio`). | [`run.rs`](../../crates/core/src/run.rs) |
| **Enrutamiento de costo por rol + calentamiento de KV-cache** | Workers en modelo económico (`haiku`), Planner/Integrador en frontier, pieza 0 de ola 1 ejecutada primero para calentar caché de prefijo, y `Ledger` por rol. | [`run.rs`](../../crates/core/src/run.rs), [`ledger.rs`](../../crates/core/src/ledger.rs) |
| **Compactación para horizonte largo sin romper prefijo** | `compact_old_tool_outputs` enmascara salidas `role == "tool"` antiguas (>1.500 bytes fuera de las 4 más recientes) cuando supera el presupuesto de contexto, manteniendo intacto `messages[0]`. | [`kernel.rs`](../../crates/core/src/kernel.rs) |
| **Guarda de Ira (freno a bucles ciegos de reintento)** | Al 3er llamado consecutivo idéntico (`tool + args`), el núcleo detiene la ejecución y exige diagnosticar la causa raíz. | [`kernel.rs`](../../crates/core/src/kernel.rs) |
| **Verificación independiente sin complacencia** | El Verificador corre en otra familia de modelo (`assert_verifier_independent`), sin acceso a `<perfil>`, tras recomprobación determinista (`contains`/`exact`/`relative`). | [`run.rs`](../../crates/core/src/run.rs), [`memory.rs`](../../crates/core/src/memory.rs) |
| **Memoria con alcance y atribución inmutable** | `MemoryJournal` append-only (`notes.jsonl`) separa notas `persona` vs `agente`, impide auto-promoción a `global` e invalida sin reescribir historial. | [`memory.rs`](../../crates/core/src/memory.rs) |
