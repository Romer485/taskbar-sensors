# Taskbar Sensors

Temperatura y uso de CPU y GPU, RAM y disco en la barra de tareas de Windows. Transparente, ligero y sin iconos.

![La franja junto al reloj](docs/franja.png)

## Instalar

1. Descarga `TaskbarSensors-Setup-x64.exe` de la [última versión](https://github.com/Romer485/taskbar-sensors/releases/latest).
2. Ábrelo y acepta el permiso de administrador. Como no tiene un certificado comercial, Windows puede avisar de «editor desconocido».
3. Para ver la temperatura de la CPU instala también [PawnIO](https://pawnio.eu), el controlador que permite leerla.

Funciona en Windows 10 (1809 o posterior) y está pensado también para Windows 11, donde aún no se ha probado.

## Usar

- **Doble clic** en la franja: configuración.
- **Clic derecho**: tema, posición y salir.
- **Moverla**: desmarca «Fijar posición» y arrástrala.

![Ventana de configuración](docs/configuracion.png)

Hay cinco temas: Limpio, Color, Barras, Cápsulas y Compacto. El texto se aclara u oscurece según lo que haya detrás,
y los números cambian a ámbar o rojo en los límites que elijas.

## Qué lee

| Dato | Origen | Requisitos |
| --- | --- | --- |
| CPU, temperatura | Temperatura del paquete | CPU Intel o AMD Ryzen, PawnIO y permisos de administrador |
| CPU, uso | El mismo contador que el Administrador de tareas | Ninguno |
| GPU, temperatura y uso | Controlador de NVIDIA o AMD; con varias, el valor más alto | GPU NVIDIA o AMD Radeon y su controlador |
| RAM | Memoria física en uso | Ninguno |
| Disco | Actividad, no espacio ocupado; con varios, el más ocupado | Ninguno |

De inicio se ven las temperaturas y la RAM. El uso de CPU, GPU y disco se enciende en Configuración → Datos, donde cada
dato se muestra u oculta por separado.

Si un sensor no está disponible aparece «—», y en Configuración → Datos se explica por qué.

La marca se detecta sola. La lectura en AMD es nueva y aún no se ha comprobado en un equipo real. Si hay una tarjeta
dedicada, la gráfica integrada en el procesador no se cuenta.

## Privacidad y seguridad

No envía datos de uso. Solo se conecta a GitHub para buscar versiones nuevas, y se puede desactivar. Las actualizaciones
se instalan cuando tú lo pides y solo si su firma es válida. «Iniciar con Windows» usa una tarea programada con permisos
de administrador; al desinstalar se elimina.

## Compilar

Necesitas Rust y las herramientas de compilación de Visual Studio.

```powershell
cargo test
cargo run
```

`publicar.ps1` crea y firma el instalador (requiere Inno Setup 6, `rsign2` y la clave de firma). El diseño está en
[docs/diseno.md](docs/diseno.md).

## Licencia

MIT. `IntelMSR.bin` y `AMDFamily17.bin` pertenecen a [PawnIO.Modules](https://github.com/namazso/PawnIO.Modules) y se
distribuyen bajo LGPL 2.1 o posterior.
