---
inclusion: always
---

# Obsession

Obsession es un harness: la conciencia, las herramientas y el método que convierten cualquier modelo en un maestro de oficio. La filosofía es el relato. Las reglas comprobables salen de su lectura técnica, y el rumbo de la visión y el roadmap.

#[[file:docs/filosofia.md]]
#[[file:docs/vision.md]]
#[[file:docs/roadmap.md]]

Cuando una tarea toque prompts, expertos, memoria o el banco de prueba, lee primero `docs/research/storm-2026-11.md`. Ahí está la evidencia de por qué el diseño es como es.

Al implementar:

- El núcleo (`crates/core`) no conoce ningún dominio. Lo propio de un oficio va en `oficios/<id>/`.
- Lo que no se negocia va en código, como guardas, no en prompts.
- Los prompts son prescriptivos y cada absoluto lleva su alcance. Ninguno dice "eres experto en X". El porqué de cada regla va en comentarios `<!-- -->`, que el núcleo no envía al modelo.
- Cuando la documentación y lo que observas en el código no coinciden, sigue lo que observas y avisa de la inconsistencia al final.
- Los subagentes corren en Haiku, y el modelo frontier se reserva para planear, juzgar y verificar.
- `docs/relato.md` solo cambia cuando cambia lo que Obsession es, y en prosa cuidada.
