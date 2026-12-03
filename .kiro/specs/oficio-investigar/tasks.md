# Implementation Plan

Depende de las tareas 1 a 3 del spec `harness`: el bloque `oficio`, `Item`, la regla `contains` y el bucle genérico.

- [x] 1. Paquete y manifiesto
  - [x] 1.1 Crear `oficios/investigar/` con `obsession-package.json`, el bloque `oficio` (prompts, `item_attrs: [claim, quote]`, regla `contains` sobre `quote`, `verdict.schema.json`, roles, tareas y brazo neutro)
    - _Requirements: 2.2, 4.1, 5.1, 5.3_

- [x] 2. Prompts y skill
  - [x] 2.1 Escribir `planner.md`, `carril.md`, `integrar.md`, `verifier.md` y `judge.md`: prescriptivos, con alcance y sin "eres experto"; el porqué de cada regla en comentarios
    - _Requirements: 1.1, 1.3, 1.4, 1.5, 2.3, 2.6, 3.1, 3.2, 3.3, 3.4_
  - [x] 2.2 Escribir `neutral.md` con el mismo largo que `carril.md` y sin contenido del oficio
    - _Requirements: 5.3_
  - [x] 2.3 Escribir la skill `citar` en tres módulos o menos
    - _Requirements: 2.1_

- [x] 3. Servidor MCP
  - [x] 3.1 Elegir el proveedor de búsqueda y anotar la decisión en `design.md` (SearXNG para desarrollo y banco, Tavily para la demo; open con Readability, 2026-11-24)
    - _Requirements: 4.3_
  - [x] 3.1b Revisar `open` por tipo de fuente y anotarlo en `design.md` (capas: PDF y YouTube con MarkItDown, académico con Europe PMC y OpenAlex, HTML con Readability, JavaScript con Obscura sin stealth; 107/120 páginas medidas, 2026-12-01)
    - _Requirements: 4.2_
  - [x] 3.2 Implementar `mcp/server.mjs` con `search` y `open` por capas, solo https, sin IPs privadas en ninguna capa, caché de 10 minutos y `BLOCKED` sin reintento; consultar Context7 para MarkItDown, Readability y las APIs de Europe PMC y OpenAlex antes de escribir cada llamada
    - _Requirements: 4.1, 4.2, 4.3, 4.4, 4.5, 4.6_
  - [x]* 3.3 Tests de `open` con fetch y DNS falsos (`mcp/test/open.test.mjs`, 9 tests incluyendo hidratación, arXiv/GitHub, Semantic Scholar y caché en disco) y medición de punta a punta: 42/48 en 82 s
    - _Requirements: 4.2, 4.5_

- [x] 4. Corrida de punta a punta
  - [x] 4.1 Correr `obsession oficio run investigar` sobre una pregunta real y revisar que cada cita esté reabierta, que exista "Sin evidencia" y que el costo aparezca (pendiente de proveedor LLM / SearXNG en vivo)
    - _Requirements: 1.2, 2.2, 2.4, 2.5, 3.2_
  - [x]* 4.2 Test de punta a punta con el LLM y el MCP falsos (`hermes_contrast.rs` + `run.rs` tests)
    - _Requirements: 2.4, 2.5_

- [ ] 5. Prueba del oficio
  - [x] 5.1 Escribir `tasks/search.json`, `tasks/held_out.json` y `tasks/checks.md`, con las reservadas de temas distintos a las de búsqueda
    - El contenido de las tareas lo aprueba la persona
    - _Requirements: 5.1, 5.2_
  - [ ] 5.2 Correr `obsession bench --oficio investigar --set held_out` y guardar el reporte para el video (pendiente de proveedor LLM / SearXNG en vivo)
    - _Requirements: 5.4_

- [x] 6. Checkpoint final (tests locales y CLI en verde; corridas en vivo pendientes de claves/SearXNG)
