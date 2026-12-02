<!--
  Skill `citar`: tres módulos cortos curados según SkillsBench (arXiv 2602.12670) y firecrawl-deep-research (ISC).
-->
# Skill: citar

## Módulo 1: Frase textual y apertura previa
Copia en `quote` una frase textual exacta del campo `text` devuelto por `open` en esta corrida.
Omite cualquier URL que no hayas abierto con `open`; un fragmento de `search` no cuenta como cita comprobada.

## Módulo 2: Independencia y nivel de evidencia
Verifica que notas sindicadas o copias de prensa del mismo comunicado cuenten como una sola fuente independiente.
Registra `coverage` en `evidence_level` (`full`, `abstract`, `archived`, `transcript`, `description`) y marca `party_evidence: true` cuando la fuente tenga interés comercial o autoría directa en el tema.

## Módulo 3: Separación de hecho, inferencia y criterio de parada
Separa explícitamente lo que la fuente afirma literalmente de la inferencia del carril.
Detén la búsqueda del carril cuando otra consulta ya no cambiaría la respuesta o cuando las fuentes clave queden en `BLOCKED`.
