# Integration Checkpoints (`e2e/`)

Run integration checkpoints against a real PostgreSQL database and `vocuc` binary:

```bash
export VOCUC_TEST_DATABASE_URL="postgres://vocuc:vocuc_dev_only@127.0.0.1:55432/postgres"
just e2e
```

`IC-1` creates a temporary database, runs `vocuc migrate` and `vocuc seed --test-data --stories 20 --chapters 5 --seed 7`, spawns `vocuc serve` on an ephemeral `127.0.0.1` port, validates all 120 story/chapter responses against `backend/openapi.json`, verifies `prev`/`next` chains and error envelopes, and cleans up.
