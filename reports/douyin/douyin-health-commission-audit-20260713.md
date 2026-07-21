# Douyin scrape report

- Task ID: `douyin-health-commission-audit-20260713`
- Mode: keyword search
- Keyword: `卫健委`
- Finished at (UTC): `2026-07-13 04:06:17`
- Pagination: API reported end of pagination

## Count reconciliation

| Metric | Count |
|---|---:|
| API-observed unique videos | 335 |
| Newly inserted/tagged rows | 266 |
| Historical rows encountered again | 69 |
| Observed IDs present after upsert | 335 |
| Present minus observed | 0 |

The search endpoint does not expose a reliable total-result count. Therefore,
`API-observed unique videos` is the defensible expected count for this run, not
a claim about every video Douyin could theoretically return.

This run used the pre-run-mapping binary: existing `ID_ONLY` rows kept their old
`task_id`, so 69 overlaps were initially displayed as a deficit. The upsert succeeded
for every observed ID; 266 were newly tagged and 69 already existed. Later runs use
the many-to-many run/video mapping and do not have this attribution ambiguity.

## Database status distribution

- Newly inserted/tagged `ID_ONLY`: 266
