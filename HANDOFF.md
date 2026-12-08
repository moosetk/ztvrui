# HANDOFF

本 fork（`moosetk/ztvrui`）在上游 [`TnZzZHlp/ztvrui`](https://github.com/TnZzZHlp/ztvrui) 之上增加 macOS ARM 原生构建、成员物理 IP 和若干无障碍改进，并自动跟随上游发版。全局规则见 [`AGENTS.md`](./AGENTS.md) 开头。

## 当前状态

- 上游 `v0.3.7` 已吸收本 fork 早期的“最后在线”和 authtoken 自动发现。合并上游时 `backend/`、`frontend/` 采用了上游版本，fork 改动在合并后重新提交。
- 补丁基线：`patches/BASE`（上游 `v0.3.7`），`patches/` 下 4 个补丁（无障碍、物理 IP、ZeroTier 并发限制、手动刷新成员）可在该基线上干净应用。`patches/SINCE` 记录该合并提交，导出脚本只重放它之后的 fork 提交。
- 用户文档：[`README_MACOS.md`](./README_MACOS.md)（中文，含下载、构建、launchd 部署）。

## 改动范围

| 部分 | 位置 |
| --- | --- |
| 物理 IP：取 `/peer` 中 `paths[].address`（优先 `preferred` 路径，否则最近收到数据的路径），保留最后已知值并持久化到 `last_seen.json` 的可选字段 `physical_ips`，接口字段为 `physicalIp` | `backend/src/services/last_seen.rs` |
| 成员表“物理 IP”列、最后在线的无障碍改进 | `frontend/src/components/NetworkDetail/NetworkMembers.vue` |
| 限制同时发往 ZeroTier 的请求为 4 个，连接被拒时重试：ZeroTier 本地接口同时新建约 8 个以上连接就会 reset，曾导致成员随机 502、列表数量跳动 | `backend/src/services/zerotier.rs` |
| 成员页不自动刷新（用户要求），只用顶栏的刷新按钮（同时刷新成员）；单个成员请求失败时沿用上次数据 | `NetworkMembers.vue`、`frontend/src/views/NetworkDetailView.vue` |
| 补丁导出/应用、macOS 构建 | `scripts/export-patches.sh`、`scripts/apply-patches.sh`、`scripts/build-macos-arm.sh` |
| 每日同步与发版 | `.github/workflows/sync-and-release-macos-arm.yml` |

`backend/` 和 `frontend/` 的改动必须同步到 `patches/`：提交后运行 `scripts/export-patches.sh`（默认基线为与 `upstream/main` 的 merge-base），它会自校验补丁能否在干净上游上复现 HEAD。上游再次吸收 fork 改动时，按 `README_MACOS.md` 6.4 末尾的说明更新 `patches/SINCE`。

## 发版策略（已与用户确认）

- 每天 02:00 UTC 同步上游：先在干净的上游 HEAD 上 `git apply --check` 补丁，无冲突则把上游合入 `main` 并刷新 `patches/`。
- **只有上游发布新 Release 时才发版**，tag 为 `<上游 tag>-macos-arm64`；已存在则跳过。手动运行时勾选 `force_build` 会追加 `-r<运行号>` 强制重发。
- 补丁冲突时在本 fork 创建或更新同名 Issue（标签 `upstream-sync-conflict`），并让工作流失败。
- 中间制品（release notes artifact，以及上游 `ci.yml`、`build.yaml` 的 artifacts）保留 1 天；正式 Release 资产不删除。

## 已知限制与注意事项

- `GITHUB_TOKEN` 不能推送 `.github/workflows/` 下的改动。上游一旦修改工作流文件，同步推送会被拦下，需要配置 `SYNC_TOKEN`（具备 `workflow` 权限的 PAT），或手动合并。
- 工作流里的 `gh` 必须通过 `GH_REPO` 指定本仓库：checkout 中有 `upstream` 远端，不指定时 `gh` 会把上游当成目标仓库。
- macOS arm64 托管 Runner 资源紧张，构建任务可能排队超时（报错 `The job was not acquired by Runner`），重跑即可。
- 截至 2026-12-08，定时任务尚未触发过一次，原因待查（cron 写法和工作流状态均正常）。
- `ci.yml`、`build.yaml` 是上游文件，本 fork 只把 artifact 保留期改为 1 天；上游改到同一处时需要手动解决冲突。
- 上游 `build.yaml` 由 `v*` tag 触发，会匹配本 fork 的 `v*-macos-arm64` tag。`GITHUB_TOKEN` 创建的 tag 不会触发它，但手动建 tag 会。因此在本 fork 中应保持该工作流为禁用状态（Actions 页面或 `gh workflow disable build.yaml`）。

## Web UI 决策（按 modern-web-guidance）

- “最后在线”排序遵循 `sortable-table` 指南：`<th scope="col">` 内放按钮，只在排序列上设置 `aria-sort`，按钮带 `aria-description`，首次点击升序、之后升降切换，排序后由 `role="status"` 播报，图标由 `th[aria-sort]` 驱动并 `aria-hidden`。按钮用 `@click` 而非 invoker commands（`commandfor`，尚未达 Baseline Widely available），即指南给出的降级方案。上游 v0.3.7 仍是“降序 → 升序 → 恢复”三态，本 fork 的补丁覆盖了它。
- 精确时间：用可聚焦的 `<time datetime>` 承载，键盘聚焦时行内显示，读屏始终可读，鼠标悬停用 `title`。完整的 `popover="hint"` + `interestfor` 方案需引入 `interestfor` polyfill，用户选择暂不引入。
- 物理 IP 按 `single-line-overflow` 指南评估：成员表是不换行加横向滚动，IP 完整显示，不截断。
- launchd 标签为 `com.moose.ztvrui`。
