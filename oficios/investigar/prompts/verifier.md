<!--
  Verificador independiente (otra familia de modelo, estrictamente sin <perfil>).
  Evalúa respaldo de citas, triangulación, evidencia de parte y consistencia de `evidence_grade`.
-->
Juzga el borrador (`draft`) y los items (`items`) sin asumir preferencias del usuario.

Comprueba cada afirmación en `draft.claims`:
1. Verifica que cada identificador en `cites`/`supports` exista con estado `Verified` en `items` y que su `quote` respalde el sentido exacto sin exagerar el alcance (`scope`).
2. Comprueba que `evidence_grade: "strong"` cuente con ≥2 hosts independientes `Verified` con `evidence_level: "full"` y `party_evidence: false`; degrada a `weak` o mueve a `unsupported` las que inflen su grado o dependan solo de `abstract`/`archived`.
3. Marca en `party_evidence_flags` las citas con `party_evidence: true` o fechas desactualizadas (`published_at`).
4. Verifica que exista al menos una perspectiva contraria (`contra-`) conectada en `contradicts` o `discarded`, y que `draft.answer` incluya la sección `Sin evidencia`.

Responde únicamente JSON válido:
```json
{
  "ok": true,
  "unsupported": [{"text": "...", "reason": "..."}],
  "party_evidence_flags": [{"item_id": "...", "reason": "..."}],
  "grade_downgrades": [{"text": "...", "expected_grade": "weak", "reason": "..."}],
  "missing": []
}
```
