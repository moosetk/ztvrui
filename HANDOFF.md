# HANDOFF

本 fork（`moosetk/ztvrui`）在上游 [`TnZzZHlp/ztvrui`](https://github.com/TnZzZHlp/ztvrui) 之上增加 macOS ARM 原生构建和成员“最后在线”功能，并自动跟随上游发版。全局规则见 [`AGENTS.md`](./AGENTS.md) 开头。

## 当前状态

- `main` 包含全部 fork 改动，跟踪 `origin/main`；`feat/macos-arm-last-seen` 是最初的功能分支，已合入。
- 补丁基线：`patches/BASE`（上游 `v0.3.6`），`patches/` 下 3 个补丁可在该基线上干净应用。
- 用户文档：[`README_MACOS.md`](./README_MACOS.md)（中文，含下载、构建、launchd 部署）。

## 改动范围

| 部分 | 位置 |
| --- | --- |
| 平台默认 ZeroTier 目录与 authtoken 发现 | `backend/src/platform.rs`，`ZeroTierConfig.auth_token_file` |
| 最后在线与物理 IP：轮询 `/peer` 的 `paths[].lastReceive` 和 `paths[].address`（优先 `preferred` 路径），内存缓存并持久化到 `config.json` 同目录的 `last_seen.json`（`physical_ips` 为可选字段，旧文件可读） | `backend/src/services/last_seen.rs`，`GET /api/network/{id}/last-seen` |
| 成员表“物理 IP”“最后在线”列 | `frontend/src/components/NetworkDetail/NetworkMembers.vue`，`frontend/src/utils/timeFormat.ts` |
| 补丁导出/应用、macOS 构建 | `scripts/export-patches.sh`、`scripts/apply-patches.sh`、`scripts/build-macos-arm.sh` |
| 每日同步与发版 | `.github/workflows/sync-and-release-macos-arm.yml` |

`backend/` 和 `frontend/` 的改动必须同步到 `patches/`：提交后运行 `scripts/export-patches.sh`（默认基线为与 `upstream/main` 的 merge-base），它会自校验补丁能否在干净上游上复现 HEAD。

## 发版策略（已与用户确认）

- 每天 02:00 UTC 同步上游：先在干净的上游 HEAD 上 `git apply --check` 补丁，无冲突则把上游合入 `main` 并刷新 `patches/`。
- **只有上游发布新 Release 时才发版**，tag 为 `<上游 tag>-macos-arm64`；已存在则跳过。手动运行时勾选 `force_build` 会追加 `-r<运行号>` 强制重发。
- 补丁冲突时创建或更新同名 Issue（标签 `upstream-sync-conflict`），并让工作流失败。
- 中间制品（release notes artifact，以及上游 `ci.yml`、`build.yaml` 的 artifacts）保留 1 天；正式 Release 资产不删除。

## 已知限制与注意事项

- `GITHUB_TOKEN` 不能推送 `.github/workflows/` 下的改动。上游一旦修改工作流文件，同步推送会被拦下，需要配置 `SYNC_TOKEN`（具备 `workflow` 权限的 PAT），或手动合并。
- `ci.yml`、`build.yaml` 是上游文件，本 fork 只把 artifact 保留期改为 1 天；上游改到同一处时需要手动解决冲突。
- 上游 `build.yaml` 由 `v*` tag 触发，会匹配本 fork 的 `v*-macos-arm64` tag。`GITHUB_TOKEN` 创建的 tag 不会触发它，但手动建 tag 会。因此在本 fork 中应保持该工作流为禁用状态（Actions 页面或 `gh workflow disable build.yaml`）。

## Web UI 决策（按 modern-web-guidance）

- “最后在线”排序遵循 `sortable-table` 指南：`<th scope="col">` 内放按钮，只在排序列上设置 `aria-sort`，按钮带 `aria-description`，首次点击升序、之后升降切换，排序后由 `role="status"` 播报，图标由 `th[aria-sort]` 驱动并 `aria-hidden`。按钮用 `@click` 而非 invoker commands（`commandfor`，尚未达 Baseline Widely available），即指南给出的降级方案。
- 精确时间：用可聚焦的 `<time datetime>` 承载，键盘聚焦时行内显示，读屏始终可读，鼠标悬停用 `title`。完整的 `popover="hint"` + `interestfor` 方案需引入 `interestfor` polyfill，用户选择暂不引入。
- launchd 标签为 `com.moose.ztvrui`。
