# 升级依赖，chrono 换成 jiff

- 类型：feat!（不兼容）
- 分支：`deps-upgrade`（从 origin/main 0.1.2 拉出，合回 main）
- 状态：实现与本地验证完成，待用户确认合并

## 需求

下游 edge_agent 正在升级到 reqwest 0.13 和 RustCrypto 0.11 系列，fds-rs 0.1.2 停在 reqwest 0.12、sha1 0.10，会同时编译两份。要求 SDK 先升级并发布；chrono 已停止维护（RUSTSEC-2026-0543），换成 jiff；TLS 行为、CLI 的时间格式、签名与线上格式保持不变；MSRV 尽量保持 1.86。

## 决定

- **TLS**：reqwest 用 `rustls-no-provider`，SDK 在 `src/tls.rs` 构造 `ClientConfig` 并通过 `tls_backend_preconfigured` 传入。provider 取进程已安装的，没有则用 ring，与 reqwest 0.12 相同；不调用 `install_default`。根证书为 `webpki-roots`。传入现成配置时 reqwest 0.13 不设置 ALPN，SDK 自己声明 `http/1.1`，与原来的 ClientHello 一致。
- **MSRV 保持 1.86**：tokio 1.55 的 `parking_lot` feature 需要更新的 Rust，只有 dev-dependencies 的 `full` 和 mockito 默认 feature 会启用它，改为逐项列出 feature。
- **hyper 1.11 起的上传泄漏在 SDK 内修复**：`cargo update` 后，对端停止读取时取消上传不再释放 body 来源（hyper 关闭连接前先 flush）。`SourceGuard` 在上传被放弃时直接释放来源，原有测试不改。guard 由整个操作持有：操作被取消或失败时释放，成功时把剩余部分留给传输层。服务端可能在 body 发完之前就响应（PR 审查提出；0.1.2 也有这个问题），所以错误响应要等详情读完再释放，否则可能中断连接；成功后不释放，因为服务端可能还在读，释放会截断一次已报告成功的请求。TCP 连接和 hyper 已缓冲的字节仍会留到对端读取或断开。
- **公开 API 用 `jiff::Timestamp`**：不再导出或包装，应用自行依赖 `jiff = "1"`，与 README 现有约定一致。
- **时间上限变小**：`Timestamp` 最晚到 9999-12-30T22:00:00.999999999Z。更晚的服务端毫秒时间戳按原有规则返回 `ProtocolViolation`，CLI 的 `--expires` 报参数错误。`9999-12-31T23:59:59Z` 因此不能再用作“永不过期”。没有静默截断，因为那会改变签名内容。
- **毫秒取整**：chrono 向下取整，`Timestamp::as_millisecond` 向零取整，1970 年之前带亚毫秒的时间会差 1 ms。`src/time.rs` 的 `epoch_millis` 保持向下取整。
- **CLI 时间格式**：jiff 的解析器比 chrono 严（不接受 `UTC`、偏移前的空格、未补零的字段），也有更宽的地方（`+08`、省略秒），所以 `fds_cli/src/time.rs` 自行解析，接受范围与 chrono 一致，仅去掉带符号的年份（如 `+2030-…`）。输出的小数位保持 0/3/6/9 位，用于 `lastModified` 和 `service exchange` 的 `expires_at`。

## 改动

- `crates/fds/src/tls.rs`、`client.rs`、`tests/tls.rs`：TLS 配置与测试。
- `crates/fds/src/idle.rs`、`upload.rs`、`client.rs`：放弃上传时释放来源。
- `crates/fds/src/time.rs`：`Date` 头、HTTP 日期解析、毫秒取整；其余源文件替换类型。
- `crates/fds_cli/src/time.rs`：`--expires` 解析与 RFC 3339 输出。
- `README.md`、`docs/cli.md`、`docs/protocol.md`。

golden 与 wire snapshot 的 fixtures 没有改动。`response_models.rs` 的时间上限用例随 `Timestamp` 的范围调整，并加入越界一毫秒被拒绝的用例。

## 验证

见执行记录。

## 执行记录
- 2026-12-22 `bash scripts/check.sh`（分支 deps-upgrade）全部通过：177 个 `test result: ok`，0 失败；含 MSRV 1.86、`cargo doc -D warnings`、`cargo package`、文档与覆盖率脚本。
- 2026-12-22 `cargo tree --target all`（`--all-features`、`--no-default-features`）与 `Cargo.lock`：没有 chrono、reqwest 0.12、digest 0.10、aws-lc-rs、aws-lc-sys。
- 2026-12-22 ClientHello 对比 reqwest 0.12 与 0.13：SNI、ALPN、加密套件相同。
- 2026-12-22 `SSL_CERT_FILE`、`SSL_CERT_DIR` 指向不存在的路径，通过 SDK 发起真实 HTTPS 请求：example.com、www.rust-lang.org、cnbj1.fds.api.xiaomi.com 握手成功并返回 HTTP 状态；self-signed.badssl.com 以 `UnknownIssuer` 被拒绝。
- 2026-12-22 `--expires` 解析与 chrono 0.4.46 对比 600 万条随机输入：约 45 万条双方接受且毫秒值相同，其余双方拒绝；差异只有超出 `Timestamp` 上限的时间和带符号的年份。
- 2026-12-22 PR 审查后补充：服务端提前返回 403 且停止读取或继续丢弃数据时，hyper 1.10.1 与 1.13.1 都会一直占用 body 来源；修复后立即释放并保留错误详情，新增测试 `early_rejection_drops_the_source_after_the_error_body_is_read` 修复前失败、修复后通过。修复后重新运行 `bash scripts/check.sh`，全部通过。
- 2026-12-22 第二次 PR 审查后补充：提前返回的 2xx 响应读到一半时取消，来源没有释放，与 README 的说明不符；修复后释放，新增测试 `cancellation_during_an_early_success_response_drops_the_source`（修复前失败）和 `early_success_does_not_truncate_the_request`（改为总是释放时失败）。
- 2026-12-22 第三次 PR 审查后修正：上一个修复把 guard 放进响应体，`do_discard` 不读响应体就丢弃，成功的 ACL、元数据等请求因此可能被截断（测试扩展到 `set_object_metadata` 后复现）。改为由操作持有 guard。`bash scripts/check.sh` 全部通过。
- **未验证**：没有真实 FDS 凭据，未对线上服务执行实际操作。
