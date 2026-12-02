# Chequeos deterministas de `oficios/investigar`

Estos chequeos se ejecutan en código sobre el `RunReport` antes de cualquier juez LLM:

1. **Citas válidas**: toda afirmación en `draft.claims` cita al menos un `item_id` que existe en `report.verified` (o está marcado explícitamente como `Blocked`, nunca `Failed` ni ausente).
2. **Solo HTTPS**: toda URL en `report.verified` empieza con `https://`.
3. **Sección `Sin evidencia`**: el informe (`draft.answer`) incluye la sección `"Sin evidencia"` (aunque no haya afirmaciones rechazadas).
4. **Perspectiva contraria**: `contract.pieces` contiene al menos una pieza cuyo `id` empieza con `contra-` o cuyo `brief` solicita explícitamente objeciones o evidencia contraria.
5. **Bloqueos separados**: ningún item `Blocked` se cuenta como `Failed` ni como `Verified`.
