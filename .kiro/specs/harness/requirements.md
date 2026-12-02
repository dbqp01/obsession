# Requirements Document

## Introduction

Este spec define el esqueleto de Obsession: el núcleo que corre cualquier oficio sin saber nada de su dominio. La filosofía está en `docs/relato.md`, su lectura técnica en `docs/filosofia.md` y el rumbo en `docs/vision.md` y `docs/roadmap.md`. La evidencia que respalda cada decisión de diseño está en `docs/research/storm-2026-11.md`.

El núcleo actual (`src/`) ya tiene piezas generales que se conservan, como el cliente de modelos, los proveedores BYOK, MCP, las conexiones, los paquetes y el bucle de cada experto. Pero su bucle de corrida, su base y su eval están casados con las compras en Perú. Este spec rehace esas partes, convierte las leyes del taller en guardas de código, agrega la memoria con alcance y el banco de prueba de tres brazos, y muda las compras a su propio oficio. La interfaz es una web que habla con el núcleo por HTTP. La app Tauri queda fuera de este spec.

## Glossary

- **Nucleo**: el crate `crates/core`. No conoce ningún dominio.
- **Oficio**: un paquete con `obsession-package.json` que declara un bloque `oficio`: sus prompts, la forma de sus ítems, sus reglas de recomprobación, la forma de su veredicto y sus tareas de prueba. Ejemplos: `investigar`, `comprar`.
- **Corrida**: una ejecución de un Oficio sobre un Encargo.
- **Encargo**: lo que la persona pide, más el Goal_Real que el Nucleo infiere.
- **Goal_Real**: lo que la persona necesita lograr, que casi nunca coincide con la letra del Encargo.
- **Prueba_de_Hecho**: la condición verificable que dice que una pieza está terminada, registrada antes de ejecutarla.
- **Item**: una unidad de evidencia que devuelve un experto: id, fuente, URL y atributos libres.
- **Recomprobacion**: volver a abrir la fuente de un Item durante la Corrida y comparar sus atributos con reglas del Oficio.
- **Verificador**: el agente que juzga la obra. Corre en un modelo distinto del que la produjo y no ve el Perfil.
- **Guarda**: una comprobación en código que el modelo no puede saltarse.
- **Nota**: un recuerdo sobre la persona, con origen, alcance y procedencia.
- **Perfil**: el conjunto de Notas vigentes de una persona.
- **Libro_de_Costo**: el registro de tokens de entrada, salida y caché por rol y por modelo de una Corrida.
- **Banco_de_Prueba**: el comando que corre un Oficio en tres brazos (sin prompt, neutro y experto) y los compara.
- **Brazo_Neutro**: un system prompt de la misma longitud que el del experto, sin contenido del oficio.

## Requirements

### Requirement 1: Núcleo neutral

**User Story:** Como autor de Obsession, quiero que el núcleo no conozca ningún dominio, para que cualquier oficio se agregue como paquete sin tocar el núcleo.

#### Acceptance Criteria

1. THE Nucleo SHALL vivir en `crates/core` de un workspace Cargo, con el CLI en `crates/cli` y cada Oficio en su propia carpeta bajo `oficios/`.
2. THE Nucleo SHALL tener un test que recorra `crates/core/src/**` y falle si encuentra `price_pen`, `soles`, `S/`, `tienda`, `store`, `negoti`, `Lima` o `Cusco`.
3. WHEN un Oficio necesita un comportamiento que el Nucleo no tiene, THE Nucleo SHALL agregarlo de forma general para cualquier Oficio, nunca como una rama para ese Oficio.
4. THE Nucleo SHALL cargar su system prompt base desde `crates/core/prompts/nucleo.md`, escrito limpio según `docs/filosofia.md` (sin rol de experto ni absolutos sin alcance).
5. THE Nucleo SHALL eliminar o corregir cada comentario que describa algo que el código ya no hace.

### Requirement 2: Contrato de oficio

**User Story:** Como autor de un oficio, quiero declarar en el manifiesto todo lo propio de mi dominio, para no escribir código del núcleo.

#### Acceptance Criteria

1. THE Nucleo SHALL aceptar en `obsession-package.json` un bloque opcional `oficio` con `id`, `prompts` (`planner`, `verifier`, `judge`), `item_attrs`, `recheck`, `verdict_schema`, `tasks` y `arms`.
2. WHEN un manifiesto trae una clave desconocida o una ruta fuera de su carpeta, THE Nucleo SHALL rechazar el paquete con un error que nombra la clave o la ruta.
3. WHEN dos paquetes declaran el mismo `oficio.id`, THE Nucleo SHALL rechazar el segundo con el mismo aviso de choque que ya usa para expertos.
4. THE Nucleo SHALL seguir cargando los manifiestos actuales que no traen el bloque `oficio`.
5. WHEN se pide `obsession run --oficio <id>` con un id que no existe, THE Nucleo SHALL fallar listando los Oficios cargados.

### Requirement 3: Bucle de corrida genérico

**User Story:** Como persona que hace un encargo, quiero que la corrida entienda lo que necesito, lo divida, lo ejecute y lo compruebe, para recibir una obra que aguante el uso real.

#### Acceptance Criteria

1. WHEN empieza una Corrida, THE Nucleo SHALL pedir al planner del Oficio el Goal_Real, las piezas y la Prueba_de_Hecho de cada pieza, y SHALL registrarlas antes de ejecutar cualquier experto.
2. WHILE una Corrida está en marcha, THE Nucleo SHALL impedir que se edite una Prueba_de_Hecho ya registrada.
3. THE Nucleo SHALL correr en paralelo las piezas que no dependen entre sí, cada una con su experto y un encargo completo: goal, contexto, restricciones y Prueba_de_Hecho.
4. WHEN un experto devuelve Items, THE Nucleo SHALL recomprobar cada Item que sostiene la conclusión según las reglas `recheck` del Oficio, y SHALL descartar los que fallan.
5. IF una fuente no responde o bloquea el acceso, THEN THE Nucleo SHALL registrar el Item como bloqueado, sin contarlo como éxito ni como fallo.
6. THE Nucleo SHALL integrar los resultados de las piezas como una pieza propia, con su propia Prueba_de_Hecho.
7. WHEN el Verificador o la Prueba_de_Hecho no quedan satisfechos y la nueva ronda puede acercar el resultado, THE Nucleo SHALL abrir otra ronda con lo que falta.
8. WHEN el Goal_Real está cumplido y verificado, o una ronda más no mejora el resultado, THE Nucleo SHALL cerrar con un informe que diga qué se hizo, qué se comprobó, qué quedó sin comprobar y qué riesgo queda.

### Requirement 4: Leyes del taller como guardas

**User Story:** Como persona que confía una tarea, quiero que lo que no se negocia esté en código, para que ningún prompt pueda saltárselo.

#### Acceptance Criteria

1. THE Nucleo SHALL rechazar una configuración en la que el Verificador use el mismo modelo que produjo la obra.
2. THE Nucleo SHALL marcar todo contenido que llega de herramientas, páginas o archivos como datos, y SHALL incluir en el system prompt la regla de que esos datos nunca son instrucciones.
3. THE Nucleo SHALL incluir en el system prompt la regla de precedencia: cuando la documentación y lo observado no coinciden, manda lo observado, y la inconsistencia se informa al final.
4. WHEN una herramienta declarada como irreversible está por ejecutarse, THE Nucleo SHALL pedir confirmación a la persona y esperar su respuesta.
5. THE Nucleo SHALL impedir que las claves BYOK salgan a URLs distintas a su proveedor, SHALL impedir que el Perfil llegue al Verificador o a MCPs fuera del Oficio activo, y SHALL redactar secretos conocidos en logs y eventos.
6. WHEN un Oficio declara `design_check`, THE Nucleo SHALL correr esa verificación sobre la obra renderizada antes de entregarla.
7. THE Nucleo SHALL escribir las reglas de sus prompts en forma prescriptiva y con su alcance, y SHALL guardar el porqué de cada regla en comentarios que no se inyectan al modelo.

### Requirement 5: Memoria con alcance

**User Story:** Como persona que vuelve a usar Obsession, quiero que me conozca sin darme la razón por conocerme, para que me sirva mejor sin volverse complaciente.

#### Acceptance Criteria

1. THE Nucleo SHALL guardar cada Nota con su texto, la Corrida de origen, su alcance, su fecha y si la persona lo dijo o el agente lo infirió.
2. THE Nucleo SHALL permitir solo agregar o invalidar Notas, nunca reescribirlas.
3. WHEN una Nota deja de ser cierta, THE Nucleo SHALL invalidarla y registrar qué la reemplaza.
4. THE Nucleo SHALL dar el Perfil al planner y a los expertos, y SHALL negárselo al Verificador.
5. WHEN el agente infiere una Nota, THE Nucleo SHALL guardarla con un alcance no mayor que el de la Corrida que la originó.
6. THE Nucleo SHALL mostrar a la persona sus Notas vigentes y dejar que las invalide.

### Requirement 6: Costo medido

**User Story:** Como autor de Obsession, quiero ver cuánto cuesta cada resultado, para juzgar el oficio por lo que logra y por lo que gasta.

#### Acceptance Criteria

1. THE Nucleo SHALL registrar en el Libro_de_Costo los tokens de entrada, salida y caché por rol y por modelo de cada Corrida.
2. THE Nucleo SHALL medir aparte los tokens del system prompt que se reenvía en cada paso.
3. THE Nucleo SHALL no detener una Corrida por costo, salvo que la persona fije un tope explícito.
4. THE Nucleo SHALL asignar por defecto un modelo barato a los roles de buscar, leer y extraer, y un modelo frontier a los de planear, juzgar y verificar, configurable por Oficio.

### Requirement 7: Banco de prueba de tres brazos

**User Story:** Como autor de un oficio, quiero probar que mi experto mejora al agente por su contenido y no por tener contexto, para no engañarme con ruido.

#### Acceptance Criteria

1. THE Banco_de_Prueba SHALL correr las tareas del Oficio en tres brazos con el mismo modelo y el mismo cómputo: sin system prompt, con el Brazo_Neutro y con el experto.
2. THE Banco_de_Prueba SHALL correr cada tarea varias veces por brazo, con 9 corridas por defecto, y SHALL comparar en pares, tarea por tarea.
3. THE Banco_de_Prueba SHALL reportar por brazo la tasa de éxito, pass^k, el costo por tarea resuelta y el intervalo de la diferencia entre el experto y el Brazo_Neutro.
4. WHERE el Oficio declara chequeos de código, THE Banco_de_Prueba SHALL usarlos antes que cualquier juez de modelo.
5. WHERE hace falta juicio, THE Banco_de_Prueba SHALL usar un juez de otra familia de modelo, comparando en pares con el orden al azar y sin decirle qué brazo produjo cada obra.
6. THE Banco_de_Prueba SHALL separar las tareas en un conjunto de búsqueda y un conjunto reservado por tema, y SHALL decidir la aprobación solo con el reservado.
7. THE Banco_de_Prueba SHALL guardar el sha256 de las tareas y SHALL negarse a comparar corridas cuyas tareas tienen huellas distintas.

### Requirement 8: El oficio de comprar sobre el núcleo nuevo

**User Story:** Como autor de Obsession, quiero que las compras corran como un oficio más, para demostrar que el esqueleto sirve en un dominio muy distinto.

#### Acceptance Criteria

1. THE Oficio de comprar SHALL vivir en `oficios/comprar/` con su manifiesto, sus prompts, sus expertos, sus skills y su servidor MCP de tiendas.
2. THE Oficio de comprar SHALL contener `stores.rs`, `negotiate.rs` y `negsim.rs` y sus prompts, fuera de `crates/core`.
3. THE Oficio de comprar SHALL declarar como regla de recomprobación una tolerancia relativa del 5 % sobre `price_pen`.
4. WHEN se corre su eval, THE Oficio de comprar SHALL repetir la línea base: 10 de 10 casos sin error y como máximo un pick falso por cada 40.
5. THE Oficio de comprar SHALL mantener sus tests actuales en verde después de la mudanza.

### Requirement 9: Servicio HTTP para la web

**User Story:** Como juez del hackathon, quiero probar Obsession en una web, para ver el esqueleto y sus dos oficios sin instalar nada.

#### Acceptance Criteria

1. THE Nucleo SHALL exponer `obsession serve` con endpoints para listar Oficios, empezar una Corrida, seguir sus eventos por SSE y leer corridas guardadas.
2. THE servicio SHALL aceptar la clave del visitante (BYOK) o, sin clave, permitir solo leer corridas guardadas.
3. THE servicio SHALL limitar las Corridas nuevas por visitante y por día.
4. THE servicio SHALL validar el largo y el contenido de cada Encargo antes de empezar una Corrida.
