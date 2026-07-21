# Douyin scrape report

- Task ID: `discover-health-authors-20260720`
- Mode: keyword search
- Keyword: `卫生健康委员会`
- Run status: `COMPLETE`
- Finished at (UTC): `2026-07-20 11:02:04`
- Pagination: API reported end of pagination

- Pagination stop reason: `api_has_more_false`

## Count reconciliation

| Metric | Count |
|---|---:|
| API-observed unique videos | 171 |
| Rows associated with this task in DB | 171 |
| DB minus observed | 0 |

The search endpoint does not expose a reliable total-result count. Therefore,
`API-observed unique videos` is the defensible expected count for this run, not
a claim about every video Douyin could theoretically return.

## Database status distribution

- `ID_ONLY`: 171
