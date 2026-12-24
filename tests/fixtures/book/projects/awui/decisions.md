---
summary: What awui decided and why
---
# Decisions

## Storage
- 2026-11-10 · Memory lives in one shared book at ~/.pi/agent/book.
- 2026-11-11 · Writers lock the book with flock on .write.lock.

## Interface
- 2026-11-12 · Routes sit under /api/memory behind the session gate.
