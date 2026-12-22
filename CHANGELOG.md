# Changelog

## [0.2.0](https://github.com/modestoma/fds-rs/compare/v0.1.2...v0.2.0) (2026-12-22)

### ⚠ BREAKING CHANGES

* chrono::DateTime<Utc> is replaced by jiff::Timestamp in
PresignObject::expires_at, PutObject::expires,
CompleteMultipartUpload::expires, PutObjectOutput::expires,
ObjectSummary::{last_modified, upload_time}, ObjectBasicInfo::upload_time,
ObjectAttributes::last_modified, GetObjectOutput::last_modified,
BucketInfo::creation_time, AppBucket::creation_time and
StorageAccessToken::expires_at.

To upgrade, add `jiff = "1"` to your dependencies and
- replace `Utc::now() + chrono::Duration::minutes(10)` with
  `Timestamp::now() + std::time::Duration::from_secs(600)`;
- replace `DateTime::from_timestamp_millis(ms)` with
  `Timestamp::from_millisecond(ms)`, and `time.timestamp_millis()` with
  `time.as_millisecond()`;
- to keep chrono in your own code, convert at the boundary through the
  milliseconds.

Timestamp ends at 9999-12-30T22:00:00.999999999Z. A later time from the
service is a ProtocolViolation, and fds_cli --expires rejects it, so
9999-12-31T23:59:59Z no longer works as "never expires". Timestamp also
prints as 2030-01-01T00:00:00Z, where DateTime<Utc> printed
2030-01-01 00:00:00 UTC.

### Features

* replace chrono with jiff in the public API ([8399c4a](https://github.com/modestoma/fds-rs/commit/8399c4aa3f4e129bab009632eaac091081d6aa1d))

### Bug Fixes

* **upload:** release the body source when an early success is abandoned ([350b59f](https://github.com/modestoma/fds-rs/commit/350b59feeb574aaeb2ed18d93a3a0092760b3022))
* **upload:** release the body source when an upload is abandoned ([da46031](https://github.com/modestoma/fds-rs/commit/da46031ffb63e06e5f44fd410df19d45055d4116))
* **upload:** release the body source when the server rejects an upload ([2fdfcff](https://github.com/modestoma/fds-rs/commit/2fdfcffeaa6f6d77a778a8fc8920c2fa632802b3))

## [0.1.2](https://github.com/modestoma/fds-rs/compare/v0.1.1...v0.1.2) (2026-11-27)

### Features

* **object:** set an object's outside access ([0689c09](https://github.com/modestoma/fds-rs/commit/0689c0954f1a17d02acf6c614bcbb0606bd54c47))

## [0.1.1](https://github.com/modestoma/fds-rs/compare/v0.1.0...v0.1.1) (2026-11-07)

### Bug Fixes

* **package:** drop vendor branding from crate metadata and READMEs ([c6247bb](https://github.com/modestoma/fds-rs/commit/c6247bba66d926c5e3466060df1dd4fd705afbec))
