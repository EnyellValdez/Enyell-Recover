; NSIS settings for the ENYELL RECOVER installer. Tauri includes this file before the pages
; are declared, so plain !defines here change how the pages are drawn.

; "Bienvenido al Asistente de Instalación de ENYELL RECOVER 2026" needs three lines: with the
; default two, "2026" is cut off on the welcome and finish pages.
!define MUI_WELCOMEPAGE_TITLE_3LINES
!define MUI_FINISHPAGE_TITLE_3LINES
