UPDATE documents SET etag = gen_random_uuid(), document = $3
WHERE place = $1 AND key = $2 AND etag = $4 RETURNING etag
