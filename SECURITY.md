# Security Policy

ENYELL RECOVER handles damaged drives and untrusted data. Its rules:

- Sources are opened **read-only**; the engine's source API has no write operation.
- Recovered files are written only through `SafeOutputDir`: sanitized names, no overwrite, no path traversal, refusal to write onto a physical source volume.
- Recovered files are never executed or opened automatically.
- No partition or file-system repair is performed during recovery.
- Every parser treats input as hostile: bounded reads, size caps, loop protection.

## Reporting a vulnerability

Please do **not** open a public issue. Use GitHub's private vulnerability reporting on
`EnyellValdez/Enyell-Recover` (Security → Report a vulnerability). Include a description,
affected version and, if possible, a minimal disk image that reproduces the problem.

## Supported versions

Only the latest released version receives security fixes; installed copies update themselves.
