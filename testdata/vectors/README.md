# Shared test vectors (ADR-047)

Exact input → expected output cases for critical behaviour. The rules are in [docs/TESTING.md](../../docs/TESTING.md) §2.

- **Generated** by `generate.py`, the reference model (pure Python standard library). CI job `vectors` re-runs it and fails on any diff.
- **Coders never edit these files.** A consumer test loads every case.
- If code and a vector disagree, report `BLOCKED: vector dispute — <file>#<case>`. Do not change either.

Regenerate (chief engineer only): `python3 testdata/vectors/generate.py`
