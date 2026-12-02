# Obsession

Harness kernel neutral en Rust (compatible con hooks de Claude Code) para ejecutar encargos directos y **oficios** verificables con MCP, memoria por persona y benchmarks reproducibles.

## Arquitectura

| Ruta | Qué contiene |
|---|---|
| `crates/core` | Núcleo compartido (`obsession-core`): loop del kernel, orquestador de oficios con checkpoints y re-verificación determinista, guardas internas y hooks de Claude Code, cliente MCP por stdio, diario de notas (`notes.jsonl`), benchmark y gestión de proveedores BYOK. |
| `crates/cli` | Binario CLI `obsession`. |
| `oficios/investigar` | Oficio de investigación: manifiesto, prompts, casos de benchmark y su servidor MCP en Node (`oficios/investigar/mcp`, Node >= 24) que expone `search` y `open`. |

## Uso de la CLI

Compila y ejecuta desde la raíz del workspace (`cargo run -p obsession -- ...` o el binario `obsession`):

```bash
# Encargo directo con el kernel y sus herramientas integradas
obsession run [--model <id>] [--max-steps <n>] "<encargo>"

# Oficios (cargados desde oficios/)
obsession oficio list
obsession oficio run <id> "<encargo>" [--person <p>] [--checkpoint-dir <dir>]
obsession oficio resume <id> <checkpoint.json> [--person <p>]

# Memoria / notas por persona (guardadas en notes.jsonl)
obsession notas list [--person <p>]
obsession notas add --person <p> --scope <s|global> --said-by <persona|agente> "<texto>"
obsession notas invalidate <note_id> [--by <motivo>]

# Benchmarks de oficios
obsession bench --oficio <id> [--runs <n>] [--set search|held_out]
obsession bench compare <a.json> <b.json>

# Estado de guardas internas y hooks externos (.claude/settings*.json, .obsession/hooks.json)
obsession hooks

# Proveedores y claves (BYOK)
obsession provider add <nombre> <url>
obsession provider list
obsession key set <nombre>
obsession key remove <nombre>
```

## Proveedores y claves (BYOK / DPAPI)

Por defecto los modelos se enrutan por el endpoint configurado en `MAGPIE_URL` (o `OBSESSION_MAIN` para el modelo principal de `obsession run`). También puedes registrar cualquier proveedor compatible con OpenAI:

```bash
obsession provider add openrouter https://openrouter.ai/api/v1
obsession key set openrouter   # lee la clave desde stdin, nunca por argumentos
obsession provider list        # muestra nombre, URL y si tiene clave
obsession key remove openrouter
```

- Para usar un proveedor registrado, prefija el modelo con `byok:<proveedor>/<modelo>` (por ejemplo `byok:openrouter/deepseek/deepseek-chat`).
- Los datos locales viven en `%LOCALAPPDATA%\Obsession` en Windows (`~/.local/share/Obsession` en otros sistemas), o en la ruta indicada por `OBSESSION_DATA_DIR`:
  - `providers.json`: proveedores sin secretos (se exige `https`, salvo `localhost`).
  - `keys/<proveedor>.key`: en Windows, cada clave se cifra con **DPAPI** vinculada al usuario actual. Fuera de Windows, define `OBSESSION_KEY_<PROVEEDOR>` en el entorno.
  - `notes.jsonl`: diario de notas por persona.

## Pruebas

```bash
# Tests de Rust (core + cli)
cargo test

# Tests del servidor MCP del oficio investigar (requiere Node >= 24)
npm --prefix oficios/investigar/mcp install
npm --prefix oficios/investigar/mcp test
```
