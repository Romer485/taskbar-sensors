# Diseño de Taskbar Sensors 2

## Para qué
Rehacer en Rust TaskbarSensors 1.1 (.NET). Muestra la temperatura de CPU y GPU y el uso de RAM en la barra
de tareas, sin el recuadro opaco que desentonaba, con temas, configuración y actualizaciones desde GitHub.

## Decisiones aprobadas
- Franja transparente, sin iconos: `CPU 44°  GPU 43°  RAM 51%`. Tema inicial: Color.
- Cinco temas: Limpio, Color, Barras, Cápsulas y Compacto. El ancho se ajusta al contenido.
- El texto se aclara u oscurece según lo que haya detrás en la barra.
- Configuración con doble clic o clic derecho.
- Arranque con Windows ya elevado, sin aviso de UAC en cada inicio.
- Avisa de versiones nuevas y las instala con un clic, tras verificar su firma.
- No toca TaskbarSensors 1.1: nombre, carpeta, tarea y ajustes son distintos.

## Fuera de esta versión
Sensores AMD, varios monitores, gráficos históricos y telemetría.

## Enfoques considerados
1. **Franja Win32 + Direct2D y configuración aparte con egui (elegido).** La franja consume poco porque la
   ventana de configuración es otro proceso que solo existe mientras está abierta.
2. Tauri/WebView2 para todo: más fácil de maquetar, pero deja un navegador en memoria todo el día.
3. Incrustarse dentro de Explorer: mejor integración, pero frágil y puede afectar a otros programas.

## Piezas
| Archivo | Qué hace |
| --- | --- |
| `config.rs` | Ajustes en `%LOCALAPPDATA%\taskbar-sensors\config.json` |
| `palette.rs` | Colores, niveles de temperatura y contraste |
| `sensors/` | CPU Intel (PawnIO), GPU NVIDIA (NVML) y RAM |
| `overlay/` | Ventana de la franja, posición y dibujo |
| `settings.rs` | Ventana de configuración |
| `autostart.rs` | Tarea programada con permisos elevados |
| `update.rs` | Búsqueda, verificación e instalación de versiones |

## Seguridad
El programa corre elevado, así que se instala en Archivos de programa, carga DLL solo desde rutas del sistema
y no ejecuta ninguna actualización sin firma válida para esa versión.
