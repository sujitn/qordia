SELECT key, etag FROM documents WHERE place = $1 AND key > $2 ORDER BY key LIMIT $3
