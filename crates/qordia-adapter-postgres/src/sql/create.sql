INSERT INTO documents (place, key, etag, document)
VALUES ($1, $2, gen_random_uuid(), $3)
ON CONFLICT DO NOTHING RETURNING etag
