# Security

Use an isolated test PAN. Keep the coordinator API on a trusted loopback
interface and restrict board management to a private network. Never clone
an active identity or restore old counter state. See [AP operations](operations.md).

## Report privately

If GitHub shows **Security → Report a vulnerability**, use that form.
Otherwise ask the maintainer for a private contact channel in a public
issue without disclosing the vulnerability. Send the affected revision,
impact and minimal reproduction privately. Use synthetic credentials.
Never attach live network keys, tokens, device backups or raw captures.
