# Design Document

## Overview

El oficio de investigar es un paquete que el núcleo carga como cualquier otro. Sus piezas se mapean al bucle genérico del spec `harness`. El planner produce las Perspectivas como piezas, los expertos son los Carriles, la recomprobación usa la regla `contains` sobre la frase citada, la pieza `integrar` escribe el informe y el Verificador, en otra familia de modelo, juzga si cada frase respalda su Afirmacion.

## Architecture

```
oficios/investigar/
├── obsession-package.json
├── prompts/
│   ├── planner.md       Goal_Real y 4-7 perspectivas, al menos una contraria
│   ├── carril.md        system prompt del experto de cada carril
│   ├── integrar.md      análisis, segunda búsqueda, hipótesis, contraste e informe
│   ├── verifier.md      ¿la frase respalda la afirmación? ¿es evidencia de parte?
│   ├── judge.md         comparación por pares para el banco de prueba
│   └── neutral.md       brazo neutro, mismo largo que carril.md
├── experts/carril.md    frontmatter: mcp web, skills citar, model worker
├── skills/citar/SKILL.md
├── verdict.schema.json
├── tasks/
│   ├── search.json      tareas para iterar
│   ├── held_out.json    tareas reservadas, de otros temas
│   └── checks.md        chequeos de código por tarea
└── mcp/
    ├── package.json     Node 24
    ├── requirements.txt markitdown[pdf,youtube-transcription], versión fija
    ├── server.mjs       tools search y open
    ├── search.mjs       adaptador searxng | tavily
    ├── open/
    │   ├── index.mjs      orden de capas, Wayback, tope de 60 s, caché
    │   ├── guard.mjs      https, IP pública en cada redirección, 10 MB máximo
    │   ├── html.mjs       fetch nativo + Readability, o Markdown si el sitio lo sirve
    │   ├── render.mjs     Obscura sin stealth, subproceso, solo con hash fijado
    │   ├── doc.mjs        MarkItDown para PDF (archivo local) y YouTube, subproceso
    │   └── scholar.mjs    Europe PMC, Unpaywall y OpenAlex
    └── test/open.test.mjs guarda, redirección a IP privada, capas, caché y tope
```

Variables de entorno del MCP: `SEARCH_PROVIDER` (`searxng` o `tavily`), `SEARXNG_URL`, `TAVILY_API_KEY`, `MARKITDOWN_BIN`, `OBSCURA_BIN` con `OBSCURA_SHA256` (sin los dos, la capa de render se apaga), `UNPAYWALL_EMAIL` (sin él, Unpaywall no se consulta), `OPEN_USER_AGENT` y `OPEN_ALLOW_ANY=1` (solo para la recomprobación del núcleo). El User-Agent por defecto se identifica como agente de investigación, con el enlace al repo, en vez de hacerse pasar por Chrome.

## Components and Interfaces

### Flujo de una corrida

1. **Planner** (frontier). Recibe la Pregunta y el Perfil. Devuelve el Goal_Real y entre 4 y 7 piezas, una por Perspectiva, cada una con su `done_when`: al menos N fuentes distintas abiertas y las preguntas abiertas que dejó.
2. **Carriles** (worker, en paralelo). Cada uno simula el diálogo de STORM: el que pregunta desde su Perspectiva y el experto que responde buscando. Devuelve notas e Items `{id, source, url, claim, quote}`.
3. **Integrar** (frontier). Lista las preguntas que ninguna nota responde. Si las hay, devuelve `missing` con carriles dirigidos por esas preguntas; el núcleo dispara la segunda ronda (paso 6 de `run.rs`) y vuelve a correr `integrar` con las notas completas. Después formula las hipótesis, las contrasta y escribe el informe con citas numeradas que apuntan a los ids de Items.
4. **Recomprobación** (código). Cada Item citado se reabre con `open` y pasa por `contains` sobre `quote`. Los que fallan van a "Sin evidencia", y los bloqueados se marcan aparte.
5. **Verificador** (otra familia, sin Perfil). Por cada Cita que pasó la recomprobación, juzga si la frase respalda la Afirmacion y si la fuente es Evidencia_de_Parte. Las que no la respaldan también van a "Sin evidencia".
6. **Cierre**. Se entrega el informe más el Libro de costo.

### Servidor MCP (`mcp/server.mjs`)

| Tool | Entrada | Salida |
|---|---|---|
| `search` | `query`, `limit` (máx. 10) | `{results: [{title, url, snippet}]}` solo https, o `{blocked}` |
| `open` | `url` https | `{url, resolved_url, via, coverage, title, text, truncated}` con el texto cortado a 20.000 caracteres, o `{url, blocked}` con su motivo |

Las dos tools devuelven JSON y nunca `isError` por un bloqueo: el puente del núcleo lee `blocked` como `Check::Blocked` y el resto como `Check::Ok`, con `text` como campo de la regla `contains`. `coverage` vale `full`, `abstract`, `archived`, `transcript` o `description`, y el Verificador lo usa para no dar por respaldada una afirmación que solo sale del resumen o de una copia vieja.

`open` solo abre URLs que salieron de un `search` del mismo proceso, o el `resolved_url` que ya devolvió. Lo demás vuelve como `blocked` con el motivo "la URL no viene de un resultado de búsqueda" (requisito 4.6, en código). La recomprobación del núcleo lanza el MCP con `OPEN_ALLOW_ANY=1`, porque reabre URLs de otra corrida del proceso. `open` rechaza URLs que no son https y las que resuelven a direcciones privadas o de loopback, antes de cada capa y en cada redirección. Cada llamada tiene un tope total de 60 segundos, y la caché por URL dura 10 minutos. `via` dice qué capa abrió la fuente y `resolved_url` desde dónde, para que la Recomprobacion vuelva por el mismo camino y el Verificador sepa si leyó la página o solo su resumen. `search` llama al proveedor de `SEARCH_PROVIDER` (ver la sección de búsqueda más abajo). Antes de escribir cada llamada se consulta Context7 o la documentación del proveedor. Ninguna tool sigue enlaces por su cuenta.

### Skill `citar`

Procedimiento corto, de tres módulos como máximo, con su porqué en comentarios:

1. Copiar la frase textual que respalda la afirmación.
2. No citar lo que no se abrió.
3. Separar lo que la fuente dice de lo que el carril infiere.

### Chequeos de código (`tasks/checks.md`)

Los chequeos se corren sobre el informe y sus Items, antes de cualquier juez:

- Toda cita numerada apunta a un Item existente.
- Ningún Item citado falló `contains`.
- La sección "Sin evidencia" existe, aunque esté vacía.
- Hay al menos una Perspectiva contraria entre las piezas del contrato.
- Toda URL es https.

## Data Models

`verdict.schema.json` define `{answer, claims: [{text, cites: [item_id]}], discarded: [{hypothesis, why}], unsupported: [{text, reason}], open_questions: [string]}`. Los Items usan los atributos `claim` y `quote`.

## Error Handling

Un carril que no encuentra fuentes devuelve notas vacías y una pregunta abierta, sin fallar. Si el proveedor de búsqueda está bloqueado para todos los carriles, la corrida cierra como bloqueada y dice por qué. Un informe que no cumple el esquema se reintenta una vez con el error, y si vuelve a fallar se entrega como no verificado.

## Testing Strategy

- `open` con `fetch` y DNS falsos (`mcp/test/open.test.mjs`): rechazo de http y de IP privada, también tras una redirección; orden de las capas con extractores falsos; caché de 10 minutos; texto cortado a 20.000 caracteres y tope de tiempo por llamada.
- Búsqueda académica por título: un título que no coincide exacto no se acepta.
- `contains` con frases normalizadas, tomado del núcleo.
- Chequeos de código sobre informes de ejemplo, uno bueno y uno con citas rotas.
- Una corrida de punta a punta con el MCP y el LLM falsos del núcleo.

## Búsqueda y apertura de páginas (decidido el 2026-11-24)

Las dos tools tienen orígenes distintos. Abrir una página se resuelve con open source dentro del propio MCP. Buscar necesita un índice de la web, y ninguna herramienta open source revisada tiene uno general propio: Firecrawl alojado en tu servidor busca a través de SearXNG o raspando DuckDuckGo (comprobado en `apps/api/src/search/providers.ts` de su repo), y SearXNG solo reenvía la consulta a otros motores.

**`open`: capas por tipo de fuente, todas open source y sin evasión** (revisado el 2026-12-01). Un solo extractor no alcanza para investigar: lo que falla con HTML son PDFs, videos y revistas detrás del reto de Cloudflare, y cada uno tiene su vía legítima. Las capas se prueban en orden y la primera que devuelve más de 500 caracteres gana:

1. **Por tipo.** Antes de bajar HTML, la URL se clasifica:
   - PDF o descarga (`.pdf`, `/pdf/`, `/download/`, o `content-type: application/pdf`): el MCP baja el archivo con su propia guarda y lo pasa a MarkItDown (MIT) como archivo local.
   - YouTube: MarkItDown con la transcripción del video.
   - Artículo académico (PMCID, DOI o PMID en la URL, o un host de revista conocido): **Europe PMC** da el texto completo si es de acceso abierto. Si no lo tiene, se prueban hasta dos PDFs abiertos: primero las copias de repositorio que lista **Unpaywall** (`oa_locations`), porque el editor suele ser el que bloquea, y después el `best_oa_location` de **OpenAlex**. Los PDFs pasan por MarkItDown. Sin DOI se busca por el título exacto del resultado de búsqueda, y se acepta solo si el título normalizado coincide, porque un título parecido trae otro artículo. Si solo hay resumen, se guarda y se prueba antes la página del editor.
2. **HTML estático.** `fetch` de Node con `Accept: text/markdown`, que usan los sitios con "Markdown for Agents" de Cloudflare, y `@mozilla/readability` (Apache-2.0) sobre `linkedom` para el resto.
3. **JavaScript.** Si la capa 2 llega vacía o con un 403 sin reto, se usa Obscura (Apache-2.0, Rust, binario nativo para Windows) como subproceso: `obscura fetch <url> --dump markdown --obey-robots --timeout 20`. Su versión va fija y con hash comprobado. Con un reto de Cloudflare no se intenta, porque en la medición no pasó ninguno.
4. **Resumen académico** guardado en la capa 1, con `coverage: abstract`.
5. **Wayback Machine.** La API de disponibilidad da la captura más cercana, que se lee con el HTML original (`id_`). Lleva `coverage: archived` y la fecha de captura en `via`.
6. **`BLOCKED`** con el motivo (`403`, `429`, `challenge`, `js`, `timeout`, `tiempo agotado`), sin reintentar.

Lo que no se usa, y por qué:

- **El build `-stealth` de Obscura y la opción de imitar el navegador de SearXNG.** Aleatorizan la huella para pasar la detección de bots, y eso choca con el requisito 4.4.
- **El MCP de Obscura.** Sus tools (`browser_click`, `browser_fill`, `browser_evaluate`) dejan navegar al modelo, contra el requisito 4.6.
- **Defuddle.** En la medición hizo peticiones de red por su cuenta (su extractor de Reddit), saltándose la guarda.
- **Firecrawl.** Es AGPL-3.0 y pide Redis y Playwright.
- **Reddit.** Responde 403 a `.json` sin OAuth, así que queda como `BLOCKED` hasta que haya una clave de su API.

MarkItDown hace I/O con los permisos del proceso, así que nunca recibe una URL que no pasó por la guarda: los PDFs le llegan como archivo local, y para YouTube solo se le pasa la URL tras comprobar el host.

**Medición del 2026-12-01** (120 URLs de 12 consultas variadas, una IP residencial, scripts en `%TEMP%\search-bench`):

| Capa | Páginas abiertas |
|---|---|
| HTML estático | 70 / 120 |
| + Obscura sin stealth | +10 (PMC, Springer, Wikipedia, clinicaltrials.gov); 3 más devolvieron el reto de Cloudflare y no cuentan |
| + Europe PMC y OpenAlex | +11 (7 con texto completo, 4 solo con resumen): JAMA, BMJ, Wiley, Cochrane, PubMed, sciencedirect |
| + MarkItDown | +16 (13 videos de YouTube, 3 PDFs) |
| Sin abrir | 13: Reddit, Facebook, Lancet, Cell, Washington Post, algunos blogs |

En total se abrieron 107 de 120 (89 %). Las 13 restantes se reportan como `BLOCKED`.

**Medición de punta a punta del MCP implementado** (2026-12-01, por stdio como `crates/core/src/mcp.rs`, 12 búsquedas reales y 48 URLs, una de cada dos, 8 en paralelo): se abrieron 42 de 48 (88 %) en 82 segundos. Las vías: Readability 26, Obscura 6, Europe PMC 4, PDF abierto 3, MarkItDown 1, Markdown servido por el sitio 1 y Wayback 1. Quedaron `BLOCKED` 6: 3 por `js`, 1 por `429`, 1 por `red` y 1 por `challenge`. Antes del tope de 60 segundos, una corrida de 120 URLs pasó de 10 minutos. Con el tope, el SearXNG de `searxng/settings.yml` y MarkItDown desde el venv del MCP, las 120 URLs se abrieron 108 (90 %) en 5 minutos 17 segundos:

| Vía | Páginas |
|---|---|
| Readability | 61 |
| Obscura | 12 |
| PDF abierto (Unpaywall u OpenAlex) | 10 |
| Markdown servido por el sitio | 6 |
| Wayback | 6 |
| MarkItDown PDF | 5 |
| Resumen de OpenAlex | 4 |
| Europe PMC | 3 |
| YouTube | 1 (solo la descripción, sin transcripción) |

Quedaron 12 en `BLOCKED`: `js` 5, `challenge` 3, y `521`, `red`, `dns` y `solo https` 1 cada uno.

Instalación del MCP: `npm install` y `python -m venv .venv` con `pip install -r requirements.txt` dentro de `mcp/`. Obscura se baja de su release v0.2.8 y su ruta va en `OBSCURA_BIN`. El hash del binario de Windows x86_64 está fijado en `obsession-package.json`, así que en otra plataforma la capa de render queda apagada hasta fijar el hash de ese binario. El CLI (`obsession oficio run`) arranca el MCP del paquete que expone `open` con `OPEN_ALLOW_ANY=1` y lo usa para la recomprobación.

**Lo que el repaso de skills y plugins sumó** (2026-12-01). Las skills de research que existen (Firecrawl, Tavily, Exa, Lightpanda) son casi siempre un prompt sobre un MCP alojado y de pago, así que no se adopta ninguna. De ese repaso vienen tres APIs oficiales y gratuitas, ya integradas como capas: Unpaywall, la Wayback Machine y `Accept: text/markdown`. El resto es método para la skill `citar` (tarea 2.3), tomado de `firecrawl-deep-research` (ISC):

- Cada afirmación lleva su pasaje.
- Las notas sindicadas o repetidas no cuentan como fuentes independientes.
- Se avisa cuando una conclusión sale solo del resumen.
- Se para cuando otra búsqueda ya no cambiaría la respuesta.

**`search`: un adaptador con dos proveedores**, elegido con `SEARCH_PROVIDER`:

- `searxng` para el desarrollo y el banco de prueba. Es SearXNG propio en Docker, gratis y con la salida JSON activada en `settings.yml`. Los motores se fijan a los que respondieron en la medición del 2026-12-01: Brave, Bing, Yahoo, Mojeek y Yandex para la web, y Crossref, OpenAlex y Semantic Scholar para lo académico. `google cse` no se usa como base, porque funciona con identificadores de búsqueda ajenos y se espera que caiga a inicios de 2027 (issue #6359 de SearXNG). Google, DuckDuckGo, Startpage y Qwant respondieron con captcha o acceso denegado. En el banco, `search` se cachea por consulta durante toda la corrida, para que los tres brazos vean los mismos resultados y no se dispare el límite de los motores. Elimina el costo de búsqueda del banco, que con Tavily serían unos 216 dólares. Su riesgo es que los motores de origen limiten o bloqueen la IP del servidor, y eso se reporta como `BLOCKED`. Los tres brazos del banco usan siempre el mismo proveedor, para que la comparación sea justa.
- `tavily` para la demo pública, con la clave de cada visitante. El plan gratis da 1.000 créditos al mes sin tarjeta, tiene `country` y `language` para español y Perú, y sus términos permiten integrarlo en apps de IA, mostrar resultados a usuarios finales y no prohíben cachear ([tavily.com/terms](https://tavily.com/terms), secciones 1.2, 3.2 y 3.5). Se fija siempre `search_depth: "basic"`, porque el modo automático puede pasar a `advanced` y cobrar el doble. Los códigos 429, 432, 433 y 434 se devuelven como `BLOCKED`. La clave no se puede compartir (sección 2), así que la del autor solo genera las corridas guardadas. Tavily puede entrenar con las consultas (6.5), y la web lo avisa.

**Descartados.** Brave pide un plan a medida para guardar resultados. Google Custom Search está cerrado a clientes nuevos y Bing se retiró en 2025. `ddgs` raspa motores y su README dice que es "para fines educativos". Mojeek tiene índice propio, pero su precio no está claro. Marginalia cubre solo la web pequeña. Parallel (1 dólar por cada 1.000 búsquedas) queda como tercer proveedor posible, si se revisan sus términos.
