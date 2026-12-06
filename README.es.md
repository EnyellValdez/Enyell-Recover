<p align="center"><img src="apps/desktop/public/logo.png" width="140" alt="ENYELL RECOVER"></p>

# ENYELL RECOVER 2026

**Motor avanzado de recuperación de datos** · Recuperación de datos y análisis forense digital

> Creado por **Enyell Valdez** · Desarrollado por **ENYELL STUDIOS** · Licencia Apache-2.0
>
> 🇬🇧 [Read in English](README.md)

ENYELL RECOVER es una herramienta de recuperación de datos de código abierto para Windows 10/11, escrita en Rust, con aplicación de escritorio y línea de comandos. Lee discos, volúmenes e imágenes de disco **en modo de solo lectura**, encuentra particiones (también las perdidas), lista archivos eliminados a partir de los metadatos de NTFS, FAT y exFAT, y recupera archivos analizando su estructura real.

> ⚠️ **Ninguna herramienta puede prometer recuperarlo todo.** Los datos sobrescritos, el TRIM de los SSD, el cifrado (p. ej. BitLocker) y los daños físicos pueden hacer que un archivo sea irrecuperable. Deja de usar la unidad afectada de inmediato y nunca recuperes archivos en la misma unidad.

## Descargar

**[Descarga la última versión](https://github.com/EnyellValdez/Enyell-Recover/releases/latest)** para Windows 10 u 11 y ejecuta el instalador:

* `ENYELL.RECOVER.2026_…_x64-setup.exe` para la mayoría de los PC (Intel / AMD);
* `ENYELL.RECOVER.2026_…_arm64-setup.exe` para PC con Windows on Arm (Snapdragon).

Los archivos `.msi` son la misma aplicación para instalaciones administradas. La app se abre como administrador, porque leer unidades sector a sector lo necesita, y las copias instaladas se actualizan solas (Configuración > Actualizaciones).

> Windows puede mostrar **"Windows protegió su PC"**: el instalador todavía no lleva certificado de firma de código. Elige **Más información** y luego **Ejecutar de todas formas**. Los instaladores se compilan desde este repositorio con el [flujo de publicación](.github/workflows/release.yml) y las actualizaciones se verifican con la clave del proyecto antes de instalarse.

<p align="center"><img src="docs/screenshots/results.png" width="820" alt="Resultados de un escaneo: archivos eliminados con su estado y el panel de destino"></p>

## Privacidad

* Sin cuenta, sin telemetría, sin anuncios. Nada sobre tus archivos o tus unidades sale de tu PC.
* La única conexión que la app hace por su cuenta es buscar actualizaciones en las versiones de este repositorio en GitHub al abrirse; puedes desactivarla en Configuración. Los enlaces (código fuente, reportar un problema) se abren en tu navegador solo cuando haces clic.
* Si falta WebView2 (Windows 10 antiguos), el instalador lo descarga de Microsoft.
* El historial de escaneos se guarda en `%LOCALAPPDATA%EnyellRecover`; los archivos recuperados van solo a la carpeta que elijas, nunca a la unidad de la que salen.

## Estado — v1.0.0

| Componente | Estado |
|---|---|
| Orígenes de solo lectura, salida segura (sin sobrescribir, sin path traversal, comprobación de mismo disco) | ✅ probado |
| Discos físicos y volúmenes: enumeración, SSD / TRIM, extraíbles, lecturas alineadas | ✅ probado en los discos de este equipo |
| Particiones: MBR (+extendidas), GPT (+cabecera de respaldo), sin tabla, búsqueda de particiones perdidas | ✅ probado |
| Motores de archivos eliminados NTFS, FAT12/16/32 y exFAT | ✅ probado en volúmenes formateados por Windows: NTFS 10/10, FAT32 9/9, exFAT 9/9 idénticos |
| ReFS, BitLocker | se detectan y se informan; no se recuperan |
| Imágenes de disco: mapa de sectores dañados, reanudación, verificación SHA-256 | ✅ probado |
| File carving: más de 30 formatos con analizadores estructurales | ✅ probado, archivos reales idénticos byte a byte |
| Reconstrucción de PNG fragmentados (dos piezas), comprobación de marcadores de reinicio JPEG | ✅ probado |
| Plugins declarativos de firmas | ✅ probado |
| Historial SQLite, sesiones reanudables, informes HTML / CSV / JSON | ✅ probado |
| Aplicación de escritorio (Tauri 2 + React), español / inglés | ✅ compila, pruebas de interfaz superadas |
| Recuperación de la Papelera de reciclaje (nombres y carpetas originales desde los registros `$I`) | ✅ probado en laboratorio |
| Salud del disco: registro SMART de NVMe (desgaste, reserva, temperatura, errores de integridad), predicción de fallos | ✅ probado en los discos de este equipo |
| Instaladores x64 y ARM64 publicados por CI; actualizaciones verificadas con la clave del proyecto | ✅ |
| Certificado de firma de código (sin aviso de SmartScreen), tasas de recuperación publicadas en volúmenes grandes y fragmentados | 🚧 ver [ROADMAP](ROADMAP.md) |

Formatos de carving: JPEG, PNG, GIF, BMP, TIFF y RAW de cámara (CR2, DNG, NEF, ARW, PEF), PSD/PSB, PDF, familia ZIP (DOCX, XLSX, PPTX, EPUB, JAR, APK), RAR 4/5, 7z, WAV, AVI, WebP, MP3, FLAC, MP4/MOV/M4A/HEIC/AVIF/CR3/3GP, MKV/WebM, SQLite, PE (EXE/DLL/SYS), ELF.

Resultados de pruebas y limitaciones conocidas: [docs/PROGRESS.md](docs/PROGRESS.md).

## Inicio rápido

Requisitos: Rust (stable, MSVC) y, para la aplicación de escritorio, Node.js. Ver [docs/BUILDING.md](docs/BUILDING.md).

```powershell
cargo build --release -p er-cli
.\target\release\enyell-recover.exe system
.\target\release\enyell-recover.exe info disk:1
.\target\release\enyell-recover.exe scan E: --deleted-only
.\target\release\enyell-recover.exe recover E: --out D:\Recuperados
.\target\release\enyell-recover.exe carve disco.img --out D:\Recuperados --plugins .\plugins\examples
.\target\release\enyell-recover.exe image disk:1 D:\disco1.img
.\target\release\enyell-recover.exe history --html 3 --out D:\sesion-3.html
```

Los discos (`disk:N`) y volúmenes (`X:`) necesitan una consola con permisos de administrador; las imágenes de disco no. Usa `enyell-recover <comando> --help` para ver todas las opciones.

Aplicación de escritorio desde el código fuente:

```powershell
cd apps\desktop
npm install
npm run tauri dev
```

Cada archivo recuperado lleva un veredicto de integridad: **verified** (estructura y sumas verificadas), **structural** (longitud según cabeceras), **truncated** (falta el final), **damaged** (falla una suma o una parte obligatoria).

## Arquitectura

Workspace de Rust: `er-core`, `er-device`, `er-partition`, `er-fs`, `er-carver`, `er-imaging`, `er-store`, `er-cli`, y la aplicación Tauri en `apps/desktop`, un cliente ligero sobre los mismos crates. Ver [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

## Contribuir

Las contribuciones son bienvenidas. Una nueva firma de archivo, como plugin ([plugins/examples](plugins/examples)) o como analizador integrado, es el mejor punto de partida. Lee [CONTRIBUTING.md](CONTRIBUTING.md) y [SECURITY.md](SECURITY.md).

## Licencia

Apache License 2.0 — © 2026 Enyell Valdez / ENYELL STUDIOS.
