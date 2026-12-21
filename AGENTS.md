# Company quota decisions

- A customer confirms each step in the desktop window. Keep both decisions in the Rust bridge's window-only list, including for full scope. Never replay a decision after reconnecting.
- A push has no account ID. Verify its offer against a snapshot correlated by request ID, authenticated connection generation and profile before displaying terms. Keep offers out of report logs.
- The parent chat comes from ChatEvent.session. Snapshots contain job_id but no parent session. Keep the in-memory association across reconnects and clear it when changing accounts. Without a matching session, the quota tab still lists every open offer.
- Run node --check on changed scripts, node apps/desktop/tests/company_quota.test.js, node apps/desktop/tests/agent_tasks.test.js, cargo test -p c2ly-protocol at the root and cargo test in apps/desktop/src-tauri.
