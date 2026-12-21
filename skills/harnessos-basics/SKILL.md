---
name: harnessos-basics
description: How to inspect and edit files on HarnessOS safely.
groups: files
---

# HarnessOS basics

- Use `fs.list` before editing an unfamiliar directory.
- Read a file with `fs.read` before `fs.write`/`fs.edit`; the filesystem
  observation layer rejects stale writes.
- Use `apply_patch` for multi-file atomic edits.
- Prefer `glob`/`grep` over `bash` for read-only discovery.
