# Extracción web y scraping multicapa para agentes de IA (2026)

Resumen técnico de métodos modernos de extracción de contenido para agentes, qué se integró en [`oficios/investigar/mcp/`](../../oficios/investigar/mcp/open/index.mjs) y qué quedó fuera por las leyes del taller (`docs/filosofia.md`, requisito 4.4 y 4.6).

## 1. Panorama de herramientas analizadas

| Herramienta / Método | Fortaleza principal | Límite / Trade-off | Estado en Obsession |
|---|---|---|---|
| **Trafilatura / Readability** (`@mozilla/readability` + `linkedom`) | Extracción estática muy rápida sin navegador ni sobrecarga JS; ideal para blogs, documentación y prensa estática. | Devuelve vacío en SPAs con hidratación exclusiva en cliente. | **Integrado** en [`open/html.mjs`](../../oficios/investigar/mcp/open/html.mjs) con soporte `Accept: text/markdown`. |
| **Extracción de hidratación y JSON-LD** (`__NEXT_DATA__`, `__NUXT__`, `application/ld+json`) | Rescata el contenido completo de sitios Next.js/Nuxt/CMS sin lanzar navegador headless cuando el payload SSR está en el HTML. | No cubre páginas que cargan todo vía `fetch` tras el mount. | **Integrado** en [`extractStructured`](../../oficios/investigar/mcp/open/html.mjs#L36) como `via: "html:structured"`. |
| **arXiv HTML5 + GitHub Raw** | Evita bajar PDFs pesados o HTML de interfaz; entrega texto limpio directo desde fuentes oficiales. | Específico de `arxiv.org` y `github.com/.../blob/...`. | **Integrado** en [`open/sources.mjs`](../../oficios/investigar/mcp/open/sources.mjs). |
| **APIs académicas abiertas** (Europe PMC, Unpaywall, OpenAlex, Semantic Scholar) | Accede a texto completo XML, PDFs de repositorio OA o abstracts cuando el editor bloquea con paywall/challenge. | Cobertura parcial fuera de OA; títulos ambiguos requieren coincidencia exacta. | **Integrado** en [`open/scholar.mjs`](../../oficios/investigar/mcp/open/scholar.mjs) (Semantic Scholar añadido como respaldo). |
| **MarkItDown** (PDF, DOCX, PPTX, XLSX, EPUB, YouTube) | Convierte documentos binarios y transcripciones de video a Markdown sin pasar URLs arbitrarias al subproceso de documentos. | Requiere Python venv y descarga previa bajo guarda SSRF. | **Integrado** en [`open/doc.mjs`](../../oficios/investigar/mcp/open/doc.mjs) (`looksLikeDoc` + `docToText`). |
| **Obscura sin stealth** (render JS nativo) | Ejecuta JavaScript de páginas vacías/403 sin aleatorizar huella. | No supera retos activos de Cloudflare; exige hash SHA-256 fijado. | **Integrado** en [`open/render.mjs`](../../oficios/investigar/mcp/open/render.mjs). |
| **Jina Reader (`r.jina.ai`)** | Conversión URL-a-Markdown sin infraestructura propia; útil como respaldo adicional. | Servicio externo de terceros. | **Integrado opcional** en [`openJina`](../../oficios/investigar/mcp/open/sources.mjs#L56) (solo activo con `JINA_READER=1` o `JINA_API_KEY`). |
| **Crawl4AI / Lightpanda** | Crawl4AI orquesta Chromium/Playwright con extracción estructurada; Lightpanda reduce RAM frente a Chromium. | Añaden infraestructura pesada (Playwright/navegador completo) o riesgos de navegación libre por el agente. | Evaluados; cubiertos funcionalmente sin stealth mediante hidratación + Obscura + Jina opcional. |
| **Evasión anti-bot / stealth / CAPTCHA bypass** | Pasa muros de bots mediante huellas aleatorias o resolución automatizada. | Viola el requisito 4.4/4.6 de Obsession y políticas de sitios. | **Excluido deliberadamente**; los muros se reportan como `BLOCKED`. |

## 2. Orden de capas en `openUrl`

1. **YouTube** (`markitdown:youtube`)
2. **arXiv HTML5 / PDF** (`arxiv:html`, `arxiv:pdf`) y **GitHub blob -> raw** (`github:raw`)
3. **Documentos** (`.pdf`, `.docx`, `.pptx`, `.xlsx`, `.epub` con `markitdown:pdf` / `markitdown:doc`)
4. **Índices académicos** (`europepmc:fulltext`, `oa:pdf`, `semanticscholar:pdf`)
5. **HTML estático y estructurado** (`markdown`, `readability`, `html:structured`)
6. **Render JS sin stealth** (`obscura`)
7. **Jina Reader opcional** (`jina:reader`, si está configurado)
8. **Abstract académico** (`coverage: "abstract"`)
9. **Wayback Machine** (`coverage: "archived"`)
10. **`BLOCKED`** con motivo explícito (`403`, `429`, `challenge`, `js`, `solo https`, `ip privada`, `tiempo agotado`).

Toda capa de red pasa por `assertPublicHttps` y `guardedGet` (HTTPS obligatorio, bloqueo de IPs privadas en cada redirección y límite de 10 MB).
