# Design Document

## Overview

El diseño conserva lo que el núcleo actual ya hace bien y rehace lo que está casado con las compras. Cada decisión lleva su evidencia en `docs/research/storm-2026-11.md`, y cada pieza cita el capítulo del relato del que sale (`docs/filosofia.md`).

## Architecture

```
obsession/
├── Cargo.toml                 workspace
├── crates/
│   ├── core/                  el esqueleto (sin dominio)
│   │   ├── prompts/nucleo.md  system prompt base
│   │   └── src/
│   │       ├── llm.rs         (se conserva)  cliente OpenAI-compatible, Usage
│   │       ├── providers.rs   (se conserva)  BYOK, DPAPI, ruteo de modelos
│   │       ├── mcp.rs         (se rehace en parte) solo cliente y servidor genéricos
│   │       ├── connections.rs (se conserva)
│   │       ├── packages.rs    (se extiende)  bloque `oficio`
│   │       ├── agent.rs       (se conserva)  bucle de experto, sin `S/` ni parsers de tienda
│   │       ├── item.rs        (nuevo)        Item, Check, reglas de recomprobación
│   │       ├── run.rs         (nuevo, reemplaza lib.rs::run)
│   │       ├── guards.rs      (nuevo)        leyes del taller
│   │       ├── memory.rs      (nuevo)        Notas con alcance
│   │       ├── ledger.rs      (nuevo)        Libro de costo
│   │       ├── bench.rs       (nuevo, reemplaza eval.rs) banco de tres brazos
│   │       ├── db.rs          (se rehace)    esquema genérico
│   │       └── serve.rs       (nuevo)        HTTP + SSE
│   └── cli/                   `obsession` (main.rs sin negociación)
├── oficios/
│   ├── investigar/            app 1 (spec oficio-investigar)
│   └── comprar/               app 2: manifiesto, prompts, expertos, skills
│       └── mcp/               crate `comprar-mcp`: stores.rs, negotiate.rs, negsim.rs
└── web/                       la proyección del relato (estática, habla con serve)
```

`packages/` desaparece: `core` y las tiendas pasan a `oficios/comprar/`. `prompts/` desaparece: cada prompt va con su dueño. `app/` (Tauri) queda en el repo sin cambios y fuera del workspace hasta después del hackathon.

## Components and Interfaces

### Contrato de oficio (`packages.rs`)

```json
{
  "name": "investigar",
  "version": "0.1.0",
  "description": "...",
  "source": "obsession",
  "experts": ["experts/buscador.md"],
  "skills": ["skills/citar"],
  "mcp_servers": { "web": { "command": "node", "args": ["{package}/mcp/server.mjs"] } },
  "oficio": {
    "id": "investigar",
    "prompts": { "planner": "prompts/planner.md", "verifier": "prompts/verifier.md", "judge": "prompts/judge.md" },
    "item_attrs": ["claim", "quote"],
    "recheck": [ { "kind": "contains", "attr": "quote", "check_field": "text" } ],
    "verdict_schema": "verdict.schema.json",
    "roles": { "worker": "haiku", "judge": "frontier" },
    "max_rounds": 3,
    "design_check": null,
    "tasks": { "search": "tasks/search.json", "held_out": "tasks/held_out.json", "checks": "tasks/checks.md" },
    "arms": { "neutral": "prompts/neutral.md" }
  }
}
```

`deny_unknown_fields` en todo el bloque, cada ruta validada con el `inside` que ya existe y cada archivo comprobado al cargar. Las reglas de recomprobación comparan `item.attrs[attr]` contra `check[check_field]` devuelto por `open`:
- `relative`: `{"kind": "relative", "attr": "price_pen", "check_field": "price_pen", "tolerance": 0.05}` (diferencia relativa numérica).
- `exact`: `{"kind": "exact", "attr": "...", "check_field": "..."}` (igualdad tras normalizar espacios y mayúsculas).
- `contains`: `{"kind": "contains", "attr": "quote", "check_field": "text"}` (el campo reabierto contiene el valor normalizado).

`design_check` es opcional (`{"command": "...", "args": [...]}`); solo corre en oficios que producen salida visual. Un `Check` cuya página bloquea vuelve `None` y se cuenta aparte.

### Item (`item.rs`)

`Item { id, source, url, attrs: Map<String, Value> }` con `#[serde(flatten)]` en `attrs` y `#[serde(alias = "store")]` en `source`, para que el JSON de las tiendas siga entrando sin cambios. `recheck_problem(rule, item, check) -> Option<String>` devuelve el motivo del fallo o `None`.

### Bucle de corrida (`run.rs`)

1. **Contrato.** El planner del Oficio devuelve `{goal_real, pieces: [{id, brief, done_when, depends_on, expert}], unknowns}`. El núcleo guarda el contrato en la base y lo congela: una pieza no se puede editar después, solo agregar (relato V, "el corte se marca antes de cortar").
2. **Reparto.** Las piezas sin dependencias pendientes corren en paralelo, cada una con su experto, en hilos como hoy (`lib.rs:104-118`). El encargo de cada una lleva el goal, el contexto, las restricciones y su `done_when`.
3. **Recomprobación.** Los Items que sostienen la conclusión se reabren con el `open` del MCP del experto y se pasan por las reglas del Oficio.
4. **Unión.** Una pieza final, `integrar`, recibe todo y tiene su propio `done_when`. Si detecta huecos que requieren nueva búsqueda, puede devolver `missing: [{brief, done_when, expert}]` para que el núcleo abra otra ronda antes de cerrar.
5. **Verificación.** Otro modelo, sin Perfil, juzga contra el `verdict_schema` y el `done_when` de cada pieza. Lo que se puede comprobar con código se comprueba antes de llamarlo. También puede devolver `missing` si una pieza no cumple su prueba.
6. **Ronda.** El núcleo abre otra ronda con las piezas de `missing` solo si se cumplen tres condiciones: (a) hay huecos o fallos de verificación, (b) la ronda anterior aportó al menos un Item válido nuevo o resolvió al menos un fallo respecto a la anterior, y (c) no se alcanzó el techo de seguridad `max_rounds` (por defecto 3). Así se evita tanto cortar antes de tiempo como girar en bucle.
7. **Cierre.** El informe trae lo hecho, lo comprobado, lo no comprobado, lo bloqueado y el Libro de costo.

Los eventos (`Emit`) se conservan como JSON por línea y alimentan tanto el CLI como el SSE.

### Guardas (`guards.rs`)

| Ley (relato VI) | Guarda |
|---|---|
| Quien hizo la obra no es quien la juzga | Error de configuración si el modelo del Verificador es el del worker o el del planner. |
| El corte se marca antes de cortar | Las piezas congeladas se guardan con hash; cualquier diferencia aborta la ronda. |
| Nada entra sin mirarlo a la cara | Toda salida de herramienta se envuelve en `<datos fuente="...">` y el prompt base dice que esos datos nunca son instrucciones. |
| Lo que no tiene vuelta se consulta | Las tools con `"irreversible": true` en su descripción pasan por `confirm()`, que en el CLI pregunta y en `serve` emite un evento y espera. |
| Lo que el dios confía va bajo llave | Las claves BYOK solo viajan a la URL de su proveedor (`providers.rs` ya lo valida), el Perfil no sale hacia el Verificador ni hacia MCPs fuera del Oficio activo, y los secretos conocidos se redactan en logs y eventos. |
| Cuando la pared y los ojos no coinciden, manda lo que se ve | Frase de precedencia en `nucleo.md`, adaptada de Xu y Wu (arXiv 2610.30571). |
| Ninguna obra sale sin rostro | Si el Oficio declara `design_check`, se corre sobre la obra renderizada. |

Las reglas de `nucleo.md` son pocas, prescriptivas y con su alcance. Su porqué va en comentarios `<!-- -->` que `run.rs` quita antes de enviar.

### Memoria (`memory.rs`)

Tabla `notes(id, person, text, scope, origin_run, said_by, created_at, invalidated_by)`. `said_by` vale `persona` o `agente`. Solo hay `add` e `invalidate`. Una Nota inferida toma por defecto el alcance del Oficio de su Corrida. El Perfil se arma con las Notas vigentes cuyo alcance cubre la Corrida, y entra al planner y a los expertos dentro de `<perfil>`. El Verificador recibe el encargo sin Perfil.

### Libro de costo (`ledger.rs`)

`Usage` (`llm.rs`) ya cuenta tokens. Se extiende con entrada, salida, caché y rol, y se agrega por Corrida. El reporte separa los tokens del system prompt reenviado. El tope de 400.000 de hoy (`llm.rs:20`) pasa a ser opcional y está apagado por defecto.

### Banco de prueba (`bench.rs`)

`obsession bench --oficio <id> [--runs 9] [--set search|held_out]`. Por cada tarea y brazo hace N corridas con el mismo modelo, guarda el resultado de los chequeos de código, después el juicio por pares (experto contra neutro, con el orden alternado por índice) y el costo. Reporta la tasa de éxito, pass^k, el costo por resuelta y la diferencia pareada con un intervalo bootstrap. Escribe `bench/<oficio>/<stamp>.json` y `.md` con `tasks_sha256`. `obsession bench compare a.json b.json` se niega si las huellas difieren.

### Servicio (`serve.rs`)

HTTP sobre la librería que se elija en las tareas (consultar Context7 antes de elegir). Expone `GET /oficios`, `POST /runs` (con encargo, oficio y clave opcional), `GET /runs/:id/events` (SSE), `GET /runs/:id` y `GET /runs?saved=1`. Valida el tamaño del encargo y aplica un límite diario por IP. Sin clave solo se pueden leer corridas guardadas.

## Data Models

`db.rs` pasa a `runs(id, oficio, encargo, goal_real, status, created_at)`, `pieces(run, id, brief, done_when, hash)`, `items(run, id, source, url, attrs JSON, status)`, `verdicts(run, piece, json)`, `notes(...)` y `ledger(run, role, model, input, output, cached)`. La base vieja se copia a `obsession.db.bak` antes de migrar. Las tablas de negociación pasan a la base propia del oficio de comprar.

## Error Handling

El planner que devuelve JSON inválido reintenta una vez y después falla la Corrida con el texto recibido. Un experto que falla deja su pieza en `error` y la ronda sigue con las demás. Un Verificador que falla usa el modelo de reserva del Oficio. Si también falla, la Corrida cierra como no verificada, nunca como verificada. Un bloqueo de fuente nunca es error.

## Testing Strategy

Los tests actuales de `packages.rs`, `llm.rs`, `providers.rs`, `connections.rs` y `agent.rs` se conservan. Los de tiendas y negociación se mudan con su código. Se agregan:

- Neutralidad del núcleo (Requirement 1.2).
- Manifiestos viejos y nuevos, con rutas fuera y claves desconocidas.
- Ida y vuelta de JSON de tienda a Item.
- Las tres reglas de recomprobación, y que un bloqueo nunca cuenta como falso.
- Congelamiento de piezas.
- Verificador con el mismo modelo, que debe ser rechazado.
- Notas solo por agregar o invalidar, y Verificador sin Perfil.
- Banco de prueba con un LLM falso y un MCP falso: tres brazos, alternancia del orden, rechazo por huella distinta.

Las propiedades (reglas de recomprobación, ida y vuelta de Item, huella de tareas) usan `proptest` con al menos 100 casos.
