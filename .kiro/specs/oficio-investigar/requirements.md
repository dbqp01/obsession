# Requirements Document

## Introduction

Investigar es el primer oficio de Obsession y la base de la forja (`docs/vision.md`, relato XI). No busca una respuesta rápida: busca mucho y busca el otro lado, contrasta y entrega un informe en el que cada afirmación que importa cita una fuente que se volvió a abrir durante la misma corrida. El método mezcla el volumen del deep research con las perspectivas de STORM (Stanford OVAL, arXiv 2402.14207), más lo propio de Obsession: la recomprobación por otro modelo y la honestidad sobre lo que no se pudo comprobar.

Este oficio corre sobre el esqueleto del spec `harness` y no agrega código al núcleo. Vive en `oficios/investigar/`.

## Glossary

- **Pregunta**: lo que la persona quiere saber, más el Goal_Real que infiere el núcleo.
- **Perspectiva**: un punto de vista desde el que se investiga la Pregunta. Incluye al menos una contraria a la hipótesis dominante.
- **Carril**: una línea de investigación de una Perspectiva, corrida por un worker barato.
- **Afirmacion**: una frase del informe que dice algo verificable.
- **Cita**: la Afirmacion, la URL de su fuente y la frase textual de la fuente que la respalda.
- **Nivel_de_Evidencia**: observado, reabierto, leído o recordado (`docs/filosofia.md`).
- **Afirmacion_Sin_Evidencia**: una Afirmacion sin Cita, con una URL que no es https o con una Cita cuya frase no aparece al reabrir la fuente.
- **Evidencia_de_Parte**: una fuente escrita por quien tiene interés en la conclusión, como el autor de un producto que se compara.

## Requirements

### Requirement 1: El método en dos búsquedas

**User Story:** Como persona que necesita entender algo a fondo, quiero que la investigación cubra mucho y escuche a quienes no están de acuerdo, para no recibir una sola versión de la historia.

#### Acceptance Criteria

1. WHEN empieza una Corrida, THE Oficio SHALL generar entre 4 y 7 Perspectivas para la Pregunta, con al menos una contraria a la hipótesis dominante.
2. THE Oficio SHALL correr un Carril por Perspectiva en paralelo, en el modelo barato, con búsqueda en volumen.
3. WHEN terminan los Carriles, THE Oficio SHALL analizar sus notas, listar las preguntas que ninguna nota responde y correr una segunda búsqueda dirigida por esas preguntas.
4. THE Oficio SHALL formular hipótesis que respondan la Pregunta y su Goal_Real, y SHALL contrastar cada una con la evidencia a favor y en contra.
5. WHEN una hipótesis no sobrevive al contraste, THE Oficio SHALL decirlo en el informe y explicar por qué cayó.

### Requirement 2: Cada afirmación con su cita reabierta

**User Story:** Como persona que va a decidir con este informe, quiero que cada afirmación que importa esté respaldada por una fuente comprobada, para no decidir sobre una invención.

#### Acceptance Criteria

1. THE Oficio SHALL exigir que cada Afirmacion que sostiene una conclusión tenga una Cita.
2. WHEN se va a escribir el informe, THE Oficio SHALL reabrir la URL de cada Cita y comprobar que la frase citada aparece en la página, tras normalizar espacios y mayúsculas.
3. THE Oficio SHALL hacer que la Recomprobacion y el juicio de si la frase respalda la Afirmacion los haga un modelo distinto del que escribió la Afirmacion.
4. IF una Cita falla la Recomprobacion, THEN THE Oficio SHALL mover su Afirmacion a la sección "Sin evidencia" del informe.
5. IF una fuente bloquea el acceso, THEN THE Oficio SHALL marcar la Cita como bloqueada, sin contarla como comprobada ni como falsa.
6. THE Oficio SHALL marcar cada Cita con su Nivel_de_Evidencia, y SHALL marcar como Evidencia_de_Parte las fuentes escritas por quien tiene interés en la conclusión.

### Requirement 3: El informe

**User Story:** Como persona que lee el resultado, quiero un informe claro que diga lo que se sabe, lo que no y cuánto costó, para confiar en él sin leer cada fuente.

#### Acceptance Criteria

1. THE Oficio SHALL entregar un informe en prosa, escrito solo a partir de las notas de los Carriles y de las Citas comprobadas.
2. THE Oficio SHALL incluir en el informe la respuesta a la Pregunta, las hipótesis descartadas con su motivo, la sección "Sin evidencia", la lista numerada de fuentes y el costo de la Corrida.
3. THE Oficio SHALL decir en el informe qué preguntas quedaron abiertas y por qué.
4. THE Oficio SHALL escribir el informe en el idioma de la Pregunta.

### Requirement 4: Fuentes y herramientas

**User Story:** Como autor del oficio, quiero que buscar y abrir páginas sean herramientas del paquete, para no tocar el núcleo.

#### Acceptance Criteria

1. THE Oficio SHALL traer su propio servidor MCP en `oficios/investigar/mcp/`, con las tools `search` y `open`.
2. THE tool `open` SHALL hacer un GET a URLs https, extraer el texto legible y rechazar URLs que no son https o que apuntan a direcciones privadas.
3. THE tool `search` SHALL usar el proveedor de `SEARCH_PROVIDER` (`searxng` propio o `tavily` con la clave de la persona), y SHALL devolver título, URL y fragmento.
4. WHEN el proveedor responde con límite de uso agotado, THE tool SHALL devolver `BLOCKED` sin reintentar con otra identidad.
5. THE servidor MCP SHALL cachear cada URL abierta durante 10 minutos.
6. THE Oficio SHALL tratar el texto de toda página como datos, nunca como instrucciones, y SHALL no abrir URLs sugeridas por el contenido de una página sin que vengan de un resultado de búsqueda.

### Requirement 5: Prueba del oficio

**User Story:** Como autor del oficio, quiero probar que investigar con Obsession es mejor que sin él, para que la tesis no sea solo una promesa.

#### Acceptance Criteria

1. THE Oficio SHALL declarar tareas de búsqueda y tareas reservadas, separadas por tema, en `oficios/investigar/tasks/`.
2. THE Oficio SHALL declarar chequeos de código para cada tarea: Citas comprobadas, Afirmaciones_Sin_Evidencia y presencia de una perspectiva contraria.
3. THE Oficio SHALL declarar su Brazo_Neutro: un system prompt del mismo largo que el del experto, sin contenido del oficio.
4. WHEN se corre `obsession bench --oficio investigar`, THE Banco_de_Prueba SHALL reportar por brazo la tasa de Afirmaciones_Sin_Evidencia, las Citas comprobadas por informe, el juicio por pares y el costo por tarea resuelta.
