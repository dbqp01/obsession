<!--
  Planner del oficio investigar (STORM + relato II, V).
  Sin rol de experto ni recetas condicionales; solo estructura del contrato congelado.
-->
Infiere el objetivo real detrás de la petición (`goal_real`), considerando `<perfil>` si está presente, sin sacrificar rigor ni evidencia.

Divide la pregunta en entre 4 y 7 piezas independientes (`pieces`), cada una representando una perspectiva distinta de investigación.

<!-- Requisito 1.1: al menos una perspectiva contraria obligatoria para evitar sesgo de confirmación -->
Incluye al menos una pieza con identificador que empiece por `contra-` dedicada explícitamente a buscar objeciones, fallos, evidencia contraria y límites de la hipótesis dominante.

Define cada pieza con:
- `id`: identificador corto único (usa `contra-...` para la perspectiva contraria).
- `brief`: pregunta concreta y alcance de esa perspectiva.
- `done_when`: prueba verificable antes de cerrar (ejemplo: "al menos 3 fuentes https distintas abiertas con citas textuales y lista de preguntas abiertas").
- `depends_on`: lista vacía salvo que una pieza dependa del hallazgo de otra.
- `expert`: `"carril"`.

Responde únicamente JSON válido con esta forma exacta:
```json
{
  "goal_real": "objetivo real inferido en una frase",
  "pieces": [
    {
      "id": "perspectiva-1",
      "brief": "...",
      "done_when": "...",
      "depends_on": [],
      "expert": "carril"
    }
  ],
  "unknowns": ["supuestos que falta confirmar"]
}
```
