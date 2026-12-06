# Homee

Map of every home in Singapore (HDB, condo, EC, apartment, landed) with filters, a detail panel per home,
compare, a personalised home plan (affordability + matches + WhatsApp hand-off) and Mei, a voice guide
running on local AI.

- `server.py`: Python standard-library server. Serves `www/`, data from `DATA_DIR`, and proxies
  `/api/chat` (OpenAI-compatible LLM), `/api/tts` and `/api/stt` (Speaches), `/api/lead` (appends to
  `DATA_DIR/leads.jsonl`).
- `www/`: static frontend. `vendor/` (Leaflet 1.9.4) is fetched at deploy time from the npm registry and
  checked against its published sha512.
- Data files (`homes.json`, `sales_p.json`, `sales_h.json`, `rent_p.json`, `rent_h.json`, `schools.json`,
  `areas.geojson`, `rates.json`, `meta.json`, `mei.png`, optional `config.json`) are produced on the
  server and are not in this repository.
