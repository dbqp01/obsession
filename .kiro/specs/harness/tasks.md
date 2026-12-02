# Implementation Plan

- [ ] 1. Workspace y mudanza sin cambio de comportamiento
  - [x] 1.1 Crear el workspace con `crates/core` y `crates/cli`; mover `llm.rs`, `providers.rs`, `mcp.rs`, `connections.rs`, `packages.rs`, `agent.rs` y `db.rs` a `crates/core/src` y `main.rs` a `crates/cli`
    - `cargo test` debe pasar igual que antes
    - _Requirements: 1.1_
  - [ ] 1.2 Crear `oficios/comprar/` y mover ahí `packages/*`, `stores.rs`, `negotiate.rs`, `negsim.rs`, `eval.rs` y los prompts de compras, con un crate `comprar-mcp` que sirva las tiendas por MCP
    - `obsession mcp <tienda>` pasa a ser el binario del oficio, y los manifiestos apuntan a él
    - _Requirements: 8.1, 8.2, 8.5_
  - [ ] 1.3 Corregir los comentarios obsoletos que encontró la auditoría: `negotiate.rs:9` (300 frente a 200 caracteres), las concesiones sin tope (`negotiate.rs:475`), `db.rs:25`, `stores.rs:1-2` y los marcadores R1-R10; quitar `tested_with` sin uso y las tiendas `wong` y `metro` sin experto
    - _Requirements: 1.5_

- [ ] 2. Contrato de oficio
  - [x] 2.1 Agregar el bloque `oficio` a `packages.rs` con validación estricta, choque de ids y error de oficio desconocido
    - _Requirements: 2.1, 2.2, 2.3, 2.5_
  - [x]* 2.2 Tests de manifiestos viejos y nuevos
    - _Requirements: 2.4_
  - [x] 2.3 Implementar `item.rs` con `Item`, `Check` y las reglas `relative`, `exact` y `contains`
    - _Requirements: 3.4, 3.5, 8.3_
  - [ ]* 2.4 Property tests de reglas, ida y vuelta de Item y bloqueo nunca falso
    - _Requirements: 3.4, 3.5_

- [ ] 3. Bucle genérico
  - [x] 3.1 Escribir `crates/core/prompts/nucleo.md` limpio según `docs/filosofia.md` (sin rol de experto ni absolutos sin alcance), con la frase de precedencia, la regla de datos y su porqué en comentarios `<!-- -->`
    - _Requirements: 1.4, 4.2, 4.3, 4.7_
  - [x] 3.2 Implementar `run.rs`: contrato congelado, reparto en paralelo, recomprobación, unión, verificación, rondas y cierre, leyendo prompts y reglas del Oficio
    - _Requirements: 3.1, 3.2, 3.3, 3.4, 3.6, 3.7, 3.8_
  - [ ] 3.3 Reescribir `db.rs` con el esquema genérico y migración con copia de respaldo
    - _Requirements: 3.1, 5.1_
  - [x] 3.4 Test de neutralidad del núcleo
    - No es opcional: es la puerta del núcleo
    - _Requirements: 1.2_

- [x] 4. Guardas, memoria y costo
  - [x] 4.1 Implementar `guards.rs`: verificador independiente, datos envueltos, confirmación de irreversibles, destino de claves y datos, verificación de diseño
    - _Requirements: 4.1, 4.2, 4.4, 4.5, 4.6_
  - [x] 4.2 Implementar `memory.rs` con Notas de solo agregar o invalidar, Perfil por alcance y Verificador sin Perfil; subcomando `obsession notas`
    - _Requirements: 5.1, 5.2, 5.3, 5.4, 5.5, 5.6_
  - [x] 4.3 Implementar `ledger.rs` y roles por modelo con tope opcional
    - _Requirements: 6.1, 6.2, 6.3, 6.4_
  - [x]* 4.4 Tests de guardas y memoria
    - _Requirements: 4.1, 5.2, 5.4_

- [ ] 5. Comprar sobre el núcleo nuevo
  - [ ] 5.1 Escribir el bloque `oficio` de `oficios/comprar` con la regla relativa del 5 % sobre `price_pen`, sus prompts y sus 10 tareas de prueba
    - _Requirements: 8.1, 8.3_
  - [ ] 5.2 Correr el eval de comprar y comprobar la línea base
    - _Requirements: 8.4_

- [x] 6. Banco de prueba
  - [x] 6.1 Implementar `bench.rs` con tres brazos, N corridas, chequeos de código primero, juez de otra familia con el orden alternado, pass^k, costo por resuelta e intervalo bootstrap
    - _Requirements: 7.1, 7.2, 7.3, 7.4, 7.5_
  - [x] 6.2 Separar las tareas en búsqueda y reservadas, y comparar por huella
    - _Requirements: 7.6, 7.7_
  - [x]* 6.3 Tests del banco con LLM y MCP falsos
    - _Requirements: 7.1, 7.5, 7.7_

- [ ] 7. Servicio y web
  - [ ] 7.1 Implementar `serve.rs` con endpoints, SSE, BYOK, límite diario y validación del encargo; consultar Context7 antes de elegir la librería HTTP
    - _Requirements: 9.1, 9.2, 9.3, 9.4_
  - [ ] 7.2 Crear `web/` como proyección del relato: el encargo, la corrida en vivo, las corridas guardadas y el banco de prueba
    - _Requirements: 9.1, 4.6_

- [ ] 8. Checkpoint final
  - Asegurar que todos los tests pasan, y preguntar a la persona si surgen dudas.
