# Roadmap de Obsession para Kiroween 2026

Deriva de [la visión](vision.md). El cierre es el 4 de diciembre de 2026 a las 2:00 pm hora del Pacífico. Quedan cuatro días de trabajo intenso (1 al 4 de diciembre). Todo el desarrollo se hace en Kiro, a partir de los specs de `.kiro/specs/` y del steering de `.kiro/steering/`.

## Qué se entrega

Un esqueleto y dos oficios, como pide la categoría Skeleton Crew. El esqueleto es el núcleo de Obsession rediseñado para no saber nada de ningún dominio: corre cualquier oficio que llegue como paquete, con sus leyes en código, su memoria con alcance y su banco de prueba de tres brazos. Los dos oficios viven en carpetas separadas:

- **Investigar** (base de la forja): deep research obsesivo en tareas atómicas y perspectivas contrarias, con cada cita reabierta y verificada por otro modelo.
- **Comprar con evidencia**: el código que ya existe, mudado a su propio paquete para demostrar que el esqueleto sirve en un dominio muy distinto.

Enseñar y construir quedan para después del hackathon, sobre el núcleo y el método de investigación ya probados.

## Lo que se conserva y lo que se rehace

La auditoría del 24 de noviembre encontró que el núcleo actual tiene buenas piezas generales y un bucle de corrida casado con las compras. Se conservan, con cambios menores, el cliente de modelos (`llm.rs`), los proveedores con claves BYOK (`providers.rs`), el cliente y servidor MCP (`mcp.rs`), las conexiones (`connections.rs`), el sistema de paquetes (`packages.rs`) y el bucle de cada experto (`agent.rs`). Se rehace el bucle de corrida (`lib.rs`), que hoy lleva precios en soles, presupuestos y tiendas cosidos por dentro. Se reescriben el esquema de la base (`db.rs`) y el eval (`eval.rs`), que solo entienden compras. Las tiendas, la negociación y su simulador (`stores.rs`, `negotiate.rs`, `negsim.rs`) se mudan enteros al oficio de comprar. El system prompt del núcleo (`crates/core/prompts/nucleo.md`) se escribe limpio siguiendo las reglas de `filosofia.md` (sin rol de experto ni absolutos sin alcance), y los comentarios obsoletos se corrigen o se borran.

La app Tauri queda fuera del hackathon. La interfaz es una web propia que proyecta el relato y habla con el núcleo por HTTP.

## Los días (sprint 1–4 dic)

| Día | Entrega | Spec |
|---|---|---|
| **1 dic (hoy)** | Núcleo neutral: workspace (`crates/core`, `crates/cli`), contrato de oficio, `Item` + `recheck`, bucle genérico (`run.rs`), `db.rs` nuevo, guardas (`guards.rs`) y test de neutralidad en verde. Mudanza de `oficios/comprar/` con sus tests pasando. | `harness` |
| **2 dic** | Oficio de `investigar` completo: manifiesto, prompts, skill `citar`, servidor MCP (`search` + `open`), corrida de punta a punta con citas reabiertas y sección "Sin evidencia". Memoria con alcance (`memory.rs`) y libro de costo (`ledger.rs`). | `oficio-investigar`, `harness` |
| **3 dic** | Banco de prueba de tres brazos (`bench.rs`) y primera corrida real de `investigar` contra el brazo neutro (`held_out`). Servicio HTTP (`serve.rs`) y `web/` con corridas guardadas + relato en inglés. | `harness`, `oficio-investigar` |
| **4 dic (hasta 2:00 pm PT)** | Video de menos de 3 minutos, texto en inglés de cómo se usó Kiro, licencia, limpieza del repo público y envío. | — |

## Puertas

Un bloque no se da por cerrado si su puerta no pasa:

- **Núcleo:** `cargo test` en verde y el test de neutralidad no encuentra rastros de compras en `crates/core`.
- **Comprar:** el oficio corre sobre el núcleo nuevo y su eval repite la línea base (10/10 casos sin error, máximo 1 pick falso por cada 40).
- **Investigar:** cada afirmación del informe cita una fuente reabierta en la misma corrida, y las no comprobadas aparecen en "Sin evidencia".
- **La forja (banco):** corre los tres brazos con varias corridas por tarea y reporta el costo por tarea resuelta, gane o pierda el experto. Que el experto gane no es la puerta: es el resultado honesto que se cuenta en el video.

## Riesgos y orden de recorte

El mayor riesgo es el tiempo: una sola persona y cuatro días. Si algo se atrasa, se recorta estrictamente en este orden:

1. La web pasa a mostrar solo corridas guardadas y el banco (sin ejecución en vivo por HTTP).
2. El oficio de comprar se entrega con menos fuentes activas (conservando las VTEX/JSON-LD fiables).
3. Lo último en caer es el banco de tres brazos, porque es lo que demuestra la tesis.

El segundo riesgo es el costo con modelos frontier, que se controla corriendo los subagentes en Haiku y reservando frontier para planear, juzgar y verificar. El tercero es que los jueces no puedan probar la web sin abrir una factura, y se resuelve con corridas guardadas más BYOK opcional.

## Decisiones cerradas y abiertas

- **Cerrada:** búsqueda con SearXNG propio para desarrollo y banco, Tavily con clave del visitante para la demo, y `open` por capas para abrir páginas: MarkItDown, Europe PMC con OpenAlex, Readability y Obscura sin stealth (`oficio-investigar/design.md`).
- **Abierta:** dónde corre el núcleo detrás del dominio si la web incluye ejecución en vivo (un servidor que pueda lanzar procesos, porque un sitio estático no basta).

## Después del hackathon

1. **Enseñar** y **Construir**, forjados sobre el núcleo neutral y el método de investigación ya probados.
2. **App de escritorio (Tauri)** sobre el núcleo nuevo y el programa para jóvenes genios como horizonte.
