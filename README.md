# Colmena

App de escritorio (Tauri, por ahora para macOS) para orquestar muchos agentes de IA desde un solo lugar.

Escribes una **meta**. El **orquestador** del proyecto, que puede ser cualquier agente o bot registrado, decide si la hace un agente solo o si la reparte en tareas con dependencias. Revisas el plan y lo lanzas. En el **tablero** ves qué agente trabaja, cuál espera tu aprobación, cuál espera a que otro termine y qué cambios están pendientes de fusionar.

## Demo

[![Demo de Colmena](docs/preview.webp)](docs/demo.mp4)

De una meta a los cambios fusionados: el orquestador propone el plan, varios agentes trabajan en paralelo, uno pide permiso y los cambios se revisan antes de pasar al proyecto. La interfaz es la de la app; la sesión y las respuestas de los agentes son datos de ejemplo.

Haz clic en la imagen para ver el [video completo](docs/demo.mp4).

## Requisitos

- Rust (`brew install rustup && rustup default stable`) y Xcode Command Line Tools
- Node 20 o superior
- Al menos una CLI de agente: Claude Code (`claude`), Hermes (`hermes`), Antigravity (`agy`), Gemini CLI u OpenCode

## Desarrollo

```bash
npm install
npm run tauri dev          # app en modo desarrollo
npm run tauri build        # .app y .dmg en src-tauri/target/release/bundle/
```

Pruebas del núcleo (rápidas, sin gastar tokens):

```bash
cd src-tauri && cargo test
```

Prueba de punta a punta con agentes reales (gasta algunos tokens). Claude planifica; `agy` crea un archivo en su worktree; se fusiona; Hermes lo lee:

```bash
cd src-tauri && cargo test e2e -- --ignored --nocapture
```

## Cómo funciona

| Pieza | Dónde |
|---|---|
| Drivers de agentes | `src-tauri/src/agents/`: `acp.rs` (Agent Client Protocol: hermes, agy, gemini…) y `claude.rs` (stream-json con permisos por stdio) |
| Meta → plan | `orchestrator/planner.rs`: prompt, extracción del JSON, validación (asignaciones válidas, sin ciclos) |
| Dispatcher | `orchestrator/mod.rs`: dependencias, límite de paralelismo, aprobaciones, cancelación |
| Aislamiento | `orchestrator/worktree.rs`: cada tarea que escribe código trabaja en su propio `git worktree` (rama `colmena/<id>`) y se fusiona cuando lo apruebas |
| Memoria | `memory.rs` (ver abajo) |
| Entorno | `env.rs`: carga el PATH de tu shell de login, porque una `.app` abierta desde Finder no lo hereda |
| Interfaz | `src/` (React 19, Tailwind 4, React Flow, Zustand) |

### Chat con cada tarea

Cada tarea se abre como un chat. Ves la conversación (Markdown, acciones agrupadas, razonamiento), las aprobaciones en línea y un composer con:

- **Mensajes de seguimiento** que continúan la misma sesión del agente: `--resume` en Claude, `session/resume` o `session/load` en ACP.
- **Modelo, effort y modo**, según lo que anuncia cada CLI (`configOptions` en ACP; flags `--model`, `--effort` y `--permission-mode` en Claude). Se aplican en el siguiente mensaje.
- **Comandos** del agente: escribe `/` y aparecen los que publica la CLI.
- **Uso**: un anillo con el contexto usado, los tokens y el coste (cuando la CLI lo reporta).
- **Archivos**: lo que la tarea creó o cambió (en su worktree o por sus herramientas de edición), más su informe, con vista previa de código, Markdown, HTML e imágenes.

### Terminales

La pestaña **Terminales** de cada proyecto abre shells interactivas reales (PTY + xterm.js) y ejecuta comandos largos (`npm run dev`) con la salida en vivo. Las URLs locales que anuncian (`http://localhost:5173`) se detectan y se abren con un clic. Al detener una terminal se cierra todo su grupo de procesos; al salir de la app no quedan servidores huérfanos.

Los agentes no ejecutan servidores ellos mismos, porque eso bloquearía la tarea. Los piden con un bloque:

````
```colmena-run
npm run dev
```
````

Colmena los lanza al terminar el turno, en el directorio de trabajo de la tarea. Si es un worktree, puedes probar los cambios antes de fusionarlos. Al fusionar, esos servidores se reinician en la carpeta del proyecto.

### Fusión (merge)

Cada tarea que modifica archivos trabaja en su propio `git worktree`, con la rama `colmena/<id>` dentro del repo del proyecto. Al terminar, Colmena confirma sus cambios en esa rama y la tarea queda en «Revisar cambios». **Fusionar** ejecuta `git merge --no-ff` hacia la rama que tengas activa en la carpeta del proyecto. Si hay conflicto, se aborta y se avisa; si sale bien, se borran el worktree y la rama. Las tareas que dependen de ella no empiezan hasta la fusión. Con «Fusionar automáticamente» esto ocurre solo.

### Previsualizar la interfaz sin Tauri

`npm run dev` y abrir `http://localhost:1420` en un navegador normal carga datos de ejemplo (`src/dev/mock.ts`, solo en desarrollo).

**Estados de una tarea:** borrador, en cola, esperando a otra, trabajando, espera aprobación, revisar cambios, hecha, falló, cancelada.

### Memoria por proyecto

Es igual para todas las CLIs y vive dentro del propio proyecto:

```
<proyecto>/.colmena/PROJECT.md              contexto del proyecto (lo editas en la pestaña Memoria)
<proyecto>/.colmena/agents/<slug>/MEMORY.md  memoria de cada agente o bot en ese proyecto
<proyecto>/.colmena/tasks/<id>.md            entrega de cada tarea (resumen + respuesta completa)
```

Antes de cada tarea, el agente recibe PROJECT.md, su MEMORY.md y los resúmenes de las tareas de las que depende. Al terminar, la sección `## Resumen` de su respuesta se añade a su MEMORY.md.

### Bots

Un bot es una plantilla sobre un agente. Define nombre, rol (lo que lee el orquestador para asignarle trabajo), instrucciones, modelo, memoria inicial y si sus permisos se aprueban solos.

## Pendiente (siguientes fases)

- Windows: rutas y entorno (el núcleo en Rust ya es portable)
- Servidor MCP propio para que los agentes se envíen mensajes directamente, no solo a través de las dependencias
