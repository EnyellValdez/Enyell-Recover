<p align="center"><img src="apps/desktop/public/logo.png" width="140" alt="ENYELL RECOVER"></p>

# ENYELL RECOVER 2026

**Motor avanzado de recuperación de datos** · Recuperación de datos y análisis forense digital

> Creado por **Enyell Valdez** · Desarrollado por **ENYELL STUDIOS** · Licencia Apache-2.0
>
> 🇬🇧 [Read in English](README.md)

ENYELL RECOVER es una herramienta de recuperación de datos de código abierto para Windows 10/11, escrita en Rust, con aplicación de escritorio y línea de comandos. Lee discos, volúmenes e imágenes de disco **en modo de solo lectura**, encuentra particiones (también las perdidas), lista archivos eliminados a partir de los metadatos de NTFS, FAT y exFAT, y recupera archivos analizando su estructura real.

> ⚠️ **Ninguna herramienta puede prometer recuperarlo todo.** Los datos sobrescritos, el TRIM de los SSD, el cifrado (p. ej. BitLocker) y los daños físicos pueden hacer que un archivo sea irrecuperable. Deja de usar la unidad afectada de inmediato y nunca recuperes archivos en la misma unidad.

## Estado — v0.9.0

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
| Actualizaciones dentro de la app desde las versiones de GitHub, verificadas con la clave del proyecto | ✅ listo; activo desde la primera versión publicada |
| Instalador firmado, métricas de recuperación publicadas | 🚧 1.0, ver [ROADMAP](ROADMAP.md) |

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

Aplicación de escritorio:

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
