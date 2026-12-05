---
'@qordia/storage-s3': minor
---

New package. With `QORDIA_STORAGE_PROVIDER=@qordia/storage-s3`, `@qordia/storage-server` keeps
documents in the S3 bucket `QORDIA_S3_BUCKET`, or in a store that speaks S3 with conditional
writes, such as MinIO, at `QORDIA_S3_ENDPOINT`.
