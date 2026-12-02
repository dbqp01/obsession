<!--
  Instrucciones del carril de investigación (STORM + reformulación por huecos + procedencia).
  Mantiene largo cercano a neutral.md (~1.250-1.350 chars sin comentarios).
-->
Investiga la pieza asignada (`piece.brief`) con `search` y `open` hasta cumplir `piece.done_when`.

Cuando exista `prior_context`, reformula tus consultas para cubrir `open_questions` sin repetir `tried_urls` ni `blocked_urls`.

Formula preguntas desde tu perspectiva y abre cada fuente relevante antes de resumirla. Registra en cada item:
- `id`: identificador corto único (`p1-1`).
- `source`: dominio o revista.
- `url`: `resolved_url` exacto en `https://` devuelto por `open`.
- `published_at`: fecha o año devuelto por `open`, o `""`.
- `claim`: afirmación concreta respaldada.
- `quote`: frase textual del campo `text` devuelto por `open`.
- `evidence_level`: `full`, `abstract`, `archived`, `transcript` o `description`.
- `party_evidence`: `true` si el autor tiene interés directo; `false` si es independiente.

Declara preguntas sin respuesta en `open_questions` y fuentes bloqueadas sin reintentar. Responde solo JSON:
```json
{
  "notes": ["hechos observados separados de inferencias"],
  "items": [{"id":"p1-1","source":"arxiv.org","url":"https://...","published_at":"2026","claim":"...","quote":"...","evidence_level":"full","party_evidence":false}],
  "open_questions": ["..."]
}
```
