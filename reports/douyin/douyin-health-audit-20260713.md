# Douyin scrape report

- Task ID: `douyin-health-audit-20260713`
- Mode: keyword search
- Keyword: `卫生`
- Finished at (UTC): `2026-07-13 04:01:27`
- Pagination: API reported end of pagination

## Count reconciliation

| Metric | Count |
|---|---:|
| API-observed unique videos | 291 |
| Rows associated with this task in DB | 291 |
| DB minus observed | 0 |

The search endpoint does not expose a reliable total-result count. Therefore,
`API-observed unique videos` is the defensible expected count for this run, not
a claim about every video Douyin could theoretically return.

## Database status distribution

- `ID_ONLY`: 291
