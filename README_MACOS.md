# ZTVRUI macOS（Apple Silicon）部署指南

本仓库是 [TnZzZHlp/ztvrui](https://github.com/TnZzZHlp/ztvrui) 的 Fork。上游自 v0.3.7 起已内置 Last Seen（最后在线）和 authtoken 自动发现，本 Fork 在此基础上增加了：

- **macOS ARM 原生构建**：`aarch64-apple-darwin` 单二进制，前端已内嵌，无需数据库；
- **物理 IP**：网络成员页显示每个节点的物理 IP（离线时显示最后已知地址），仿 ZeroTier Central；
- **无障碍改进**：最后在线时间可用键盘聚焦查看精确时间，排序按钮符合可排序表格的无障碍规范；
- **每日自动同步上游并发布 macOS ARM Release**（见[第 6 节](#6-上游同步与补丁维护)）。

> 下文命令均可直接复制到「终端」执行。约定的目录布局：
>
> | 用途 | 路径 |
> | --- | --- |
> | 程序 | `/usr/local/bin/ztvrui` |
> | 配置 | `/usr/local/etc/ztvrui/config.json` |
> | Last Seen 缓存 | `/usr/local/etc/ztvrui/last_seen.json`（自动生成，与 `config.json` 同目录） |
> | 日志 | LaunchAgent：`~/Library/Logs/ztvrui.log`；LaunchDaemon：`/var/log/ztvrui.log` |

---

## 1. 环境要求

- Apple Silicon Mac（M1 / M2 / M3 / M4 系列），macOS 11 Big Sur 及以上；
- 宿主机已安装并运行 **ZeroTier One**（本文以 **1.16.2** 为例，[官方下载](https://www.zerotier.com/download/)）。

确认环境：

```bash
uname -m                      # 应输出 arm64（若输出 x86_64，说明终端运行在 Rosetta 下）
sw_vers -productVersion
sudo zerotier-cli info        # 应输出 200 info <节点ID> 1.16.2 ONLINE
```

---

## 2. 获取与更新程序

### 2.1 从 Releases 下载（推荐）

```bash
cd /tmp
curl -fLO https://github.com/moosetk/ztvrui/releases/latest/download/ztvrui-macos-arm64.tar.gz
curl -fLO https://github.com/moosetk/ztvrui/releases/latest/download/ztvrui-macos-arm64.tar.gz.sha256
shasum -a 256 -c ztvrui-macos-arm64.tar.gz.sha256      # 输出 "ztvrui-macos-arm64.tar.gz: OK" 才继续
tar -xzf ztvrui-macos-arm64.tar.gz

sudo mkdir -p /usr/local/bin
sudo install -m 755 ztvrui-macos-arm64/ztvrui /usr/local/bin/ztvrui
cat ztvrui-macos-arm64/VERSION
```

压缩包内容：`ztvrui`（二进制）、`README_MACOS.md`、`example.config.json`、`LICENSE`、`VERSION`。
所有历史版本见 [Releases 页面](https://github.com/moosetk/ztvrui/releases)。每个 Release 对应一个上游正式版本（如 `v0.3.6-macos-arm64` 对应上游 `v0.3.6`），说明中列出了上游变更与已应用的补丁。

### 2.2 解除 Gatekeeper 拦截

用浏览器下载的文件会带 `com.apple.quarantine` 属性，首次运行会提示「无法验证开发者」。执行：

```bash
sudo xattr -d com.apple.quarantine /usr/local/bin/ztvrui 2>/dev/null || true
xattr -l /usr/local/bin/ztvrui      # 无输出即表示已清除
/usr/local/bin/ztvrui --help        # 能输出帮助即可正常运行
```

> 用 `curl` 下载的文件默认不带该属性，执行上面的命令也无副作用。

### 2.3 更新程序

重复 [2.1](#21-从-releases-下载推荐) 下载并 `install` 覆盖 `/usr/local/bin/ztvrui`，然后重启服务（见 [4.4](#44-常用-launchctl-命令)）。配置和 `last_seen.json` 不受影响。

### 2.4 本机源码编译

```bash
# 依赖：Xcode 命令行工具、Rust、Node.js、pnpm
xcode-select --install 2>/dev/null || true
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
source "$HOME/.cargo/env"
brew install node && corepack enable pnpm      # 或使用你习惯的 Node 安装方式

git clone https://github.com/moosetk/ztvrui.git && cd ztvrui
scripts/build-macos-arm.sh --package
# 产物：build/macos-arm64/ztvrui
#       build/macos-arm64/ztvrui-macos-arm64.tar.gz(.sha256)
sudo install -m 755 build/macos-arm64/ztvrui /usr/local/bin/ztvrui
```

脚本会依次：`pnpm install && pnpm build` → 把 `frontend/dist` 嵌入 `backend/dist` → `cargo build --release --target aarch64-apple-darwin`（最低系统版本 macOS 11）→ 校验产物为 arm64 且可启动。

---

## 3. 配置并对接本机控制器

### 3.1 获取 ZeroTier authtoken

macOS 上 ZeroTier 的数据目录是 `/Library/Application Support/ZeroTier/One`，token 文件仅 root 可读：

```bash
sudo cat "/Library/Application Support/ZeroTier/One/authtoken.secret"; echo
```

token 有两种提供方式，二选一：

- **方式 A：写入 `config.json`**（最直观，LaunchAgent / LaunchDaemon 都适用）——把上面输出填到 `zerotier.auth_token`。
- **方式 B：留空自动读取**——`zerotier.auth_token` 设为 `""`，程序按以下顺序查找（与 `zerotier-cli` 一致）：
  1. `zerotier.auth_token_file`（如配置）；
  2. `~/Library/Application Support/ZeroTier/authtoken.secret`（当前用户的副本）；
  3. `/Library/Application Support/ZeroTier/One/authtoken.secret`（仅 root 可读，适合 LaunchDaemon）。

  以普通用户（LaunchAgent）运行时，可先复制一份用户副本：

  ```bash
  mkdir -p ~/Library/Application\ Support/ZeroTier
  sudo cat "/Library/Application Support/ZeroTier/One/authtoken.secret" \
    > ~/Library/Application\ Support/ZeroTier/authtoken.secret
  chmod 600 ~/Library/Application\ Support/ZeroTier/authtoken.secret
  ```

从文件读取的 token 不会被写回 `config.json`（例如在 WebUI 修改密码时）。

### 3.2 编写 config.json

```bash
sudo mkdir -p /usr/local/etc/ztvrui
sudo tee /usr/local/etc/ztvrui/config.json >/dev/null <<EOF
{
  "info": {
    "username": "admin",
    "password": "\$2b\$08\$L0G551nXjXw78mUANEC31uUXyx2SsEsmYkq7xPsa2umnQ/YSBeYV6"
  },
  "listen": "0.0.0.0:7000",
  "api_keys": [],
  "jwt_secret": "$(openssl rand -hex 32)",
  "zerotier": {
    "auth_token": "$(sudo cat "/Library/Application Support/ZeroTier/One/authtoken.secret")",
    "address": "http://127.0.0.1:9993"
  }
}
EOF
```

字段说明：

| 字段 | 说明 |
| --- | --- |
| `info.password` | bcrypt 哈希，上例对应默认密码 `password`，**首次登录后请在 WebUI 右上角修改**，或用 `htpasswd -bnBC 10 "" '新密码' \| tr -d ':\n'` 生成后替换 |
| `listen` | 仅本机访问用 `127.0.0.1:7000`；局域网 / ZeroTier 网内访问用 `0.0.0.0:7000` |
| `api_keys` | 可选，自动化脚本通过 `X-API-Key` 调用 `/ztapi/*` 与 `/api/network/*/last-seen` |
| `jwt_secret` | 可选，WebUI 登录令牌签名密钥；不填则使用 ZeroTier token 派生 |
| `zerotier.auth_token` | 见 3.1；留空 `""` 则自动读取 |
| `zerotier.auth_token_file` | 可选，显式指定 token 文件路径 |
| `zerotier.address` | 本机 ZeroTier 服务 API，默认 `http://127.0.0.1:9993` |

收紧权限（配置含密钥）：

```bash
# 以 LaunchAgent（当前用户）运行：目录和文件归当前用户
sudo chown -R "$(id -un)":staff /usr/local/etc/ztvrui
# 以 LaunchDaemon（root）运行则改为：sudo chown -R root:wheel /usr/local/etc/ztvrui

sudo chmod 700 /usr/local/etc/ztvrui
sudo chmod 600 /usr/local/etc/ztvrui/config.json
ls -la /usr/local/etc/ztvrui
```

> 运行用户必须对该目录**有写权限**：WebUI 修改密码会改写 `config.json`，Last Seen 缓存 `last_seen.json` 也写在这里。

### 3.3 验证与本机 ZeroTier API 的通讯

```bash
TOKEN="$(sudo cat "/Library/Application Support/ZeroTier/One/authtoken.secret")"
curl -s -H "X-ZT1-Auth: $TOKEN" http://127.0.0.1:9993/status | python3 -m json.tool | head -n 12
curl -s -H "X-ZT1-Auth: $TOKEN" http://127.0.0.1:9993/controller             # 控制器状态
curl -s -H "X-ZT1-Auth: $TOKEN" http://127.0.0.1:9993/controller/network     # 本控制器的网络列表
curl -s -H "X-ZT1-Auth: $TOKEN" http://127.0.0.1:9993/peer | python3 -m json.tool | head -n 30
```

`/status` 中 `"online": true`、`"version": "1.16.2"` 即正常；返回 `401` 说明 token 错误。

前台试运行（`Ctrl+C` 退出）：

```bash
/usr/local/bin/ztvrui -c /usr/local/etc/ztvrui/config.json -l debug
# 另开终端：
curl -s -o /dev/null -w "%{http_code}\n" http://127.0.0.1:7000/     # 200
open http://127.0.0.1:7000
```

---

## 4. 开机自启（launchd）

### 4.1 两种方式如何选

| | LaunchAgent | LaunchDaemon |
| --- | --- | --- |
| plist 位置 | `~/Library/LaunchAgents/` | `/Library/LaunchDaemons/` |
| 启动时机 | **用户登录桌面后** | **开机即启动**，无需任何用户登录 |
| 运行身份 | 当前用户 | root（可用 `UserName` 指定其他用户） |
| 读取系统 authtoken | 需方式 A 或用户副本 | 可直接读取（方式 B） |
| 适用场景 | 个人 Mac、日常开着登录的机器 | Mac mini / 无人值守的家庭服务器、断电来电自动恢复 |

两者**只选一种**，不要同时加载。ztvrui 启动时不依赖 ZeroTier 已就绪（请求按需转发，Last Seen 轮询失败会自动重试），因此无需配置启动顺序。

### 4.2 方式一：LaunchAgent（登录后自启）

```bash
LABEL=com.moose.ztvrui
PLIST=~/Library/LaunchAgents/$LABEL.plist
mkdir -p ~/Library/LaunchAgents ~/Library/Logs

cat > "$PLIST" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>$LABEL</string>
  <key>ProgramArguments</key>
  <array>
    <string>/usr/local/bin/ztvrui</string>
    <string>-c</string>
    <string>/usr/local/etc/ztvrui/config.json</string>
    <string>-l</string>
    <string>info</string>
  </array>
  <key>WorkingDirectory</key>
  <string>/usr/local/etc/ztvrui</string>
  <key>RunAtLoad</key>
  <true/>
  <key>KeepAlive</key>
  <true/>
  <key>ThrottleInterval</key>
  <integer>10</integer>
  <key>StandardOutPath</key>
  <string>$HOME/Library/Logs/ztvrui.log</string>
  <key>StandardErrorPath</key>
  <string>$HOME/Library/Logs/ztvrui.log</string>
</dict>
</plist>
EOF

plutil -lint "$PLIST"
launchctl bootstrap gui/$(id -u) "$PLIST"
launchctl enable gui/$(id -u)/$LABEL
launchctl print gui/$(id -u)/$LABEL | grep -E "state|pid"
```

### 4.3 方式二：LaunchDaemon（开机即自启，无需登录）

```bash
LABEL=com.moose.ztvrui
PLIST=/Library/LaunchDaemons/$LABEL.plist

sudo tee "$PLIST" >/dev/null <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>$LABEL</string>
  <key>ProgramArguments</key>
  <array>
    <string>/usr/local/bin/ztvrui</string>
    <string>-c</string>
    <string>/usr/local/etc/ztvrui/config.json</string>
    <string>-l</string>
    <string>info</string>
  </array>
  <key>WorkingDirectory</key>
  <string>/usr/local/etc/ztvrui</string>
  <key>RunAtLoad</key>
  <true/>
  <key>KeepAlive</key>
  <true/>
  <key>ThrottleInterval</key>
  <integer>10</integer>
  <key>StandardOutPath</key>
  <string>/var/log/ztvrui.log</string>
  <key>StandardErrorPath</key>
  <string>/var/log/ztvrui.log</string>
  <!-- 如需以普通用户运行，取消注释并确保该用户可写 /usr/local/etc/ztvrui：
  <key>UserName</key>
  <string>你的用户名</string>
  -->
</dict>
</plist>
EOF

sudo chown root:wheel "$PLIST"
sudo chmod 644 "$PLIST"
sudo chown -R root:wheel /usr/local/etc/ztvrui      # 以 root 运行时
sudo plutil -lint "$PLIST"
sudo launchctl bootstrap system "$PLIST"
sudo launchctl enable system/$LABEL
sudo launchctl print system/$LABEL | grep -E "state|pid"
```

若开启了 macOS 防火墙，并且需要从其他设备访问 `0.0.0.0:7000`，放行该程序：

```bash
sudo /usr/libexec/ApplicationFirewall/socketfilterfw --add /usr/local/bin/ztvrui
sudo /usr/libexec/ApplicationFirewall/socketfilterfw --unblockapp /usr/local/bin/ztvrui
```

### 4.4 常用 launchctl 命令

先设置变量（与上文一致）：

```bash
LABEL=com.moose.ztvrui
```

| 操作 | LaunchAgent | LaunchDaemon |
| --- | --- | --- |
| 查看状态 | `launchctl print gui/$(id -u)/$LABEL` | `sudo launchctl print system/$LABEL` |
| **更新程序后重启** | `launchctl kickstart -k gui/$(id -u)/$LABEL` | `sudo launchctl kickstart -k system/$LABEL` |
| 停止并卸载 | `launchctl bootout gui/$(id -u)/$LABEL` | `sudo launchctl bootout system/$LABEL` |
| 重新加载 plist | 先 `bootout`，再按 4.2 执行 `bootstrap` | 先 `bootout`，再按 4.3 执行 `bootstrap` |
| 实时日志 | `tail -f ~/Library/Logs/ztvrui.log` | `sudo tail -f /var/log/ztvrui.log` |

完整更新流程示例（LaunchDaemon）：

```bash
cd /tmp
curl -fLO https://github.com/moosetk/ztvrui/releases/latest/download/ztvrui-macos-arm64.tar.gz
curl -fLO https://github.com/moosetk/ztvrui/releases/latest/download/ztvrui-macos-arm64.tar.gz.sha256
shasum -a 256 -c ztvrui-macos-arm64.tar.gz.sha256 && tar -xzf ztvrui-macos-arm64.tar.gz
sudo install -m 755 ztvrui-macos-arm64/ztvrui /usr/local/bin/ztvrui
sudo xattr -d com.apple.quarantine /usr/local/bin/ztvrui 2>/dev/null || true
sudo launchctl kickstart -k system/com.moose.ztvrui
```

服务收到停止信号（`kickstart -k` / `bootout` 发送的 SIGTERM）时会先把 Last Seen 缓存写盘再退出。

彻底卸载：

```bash
LABEL=com.moose.ztvrui
launchctl bootout gui/$(id -u)/$LABEL 2>/dev/null; rm -f ~/Library/LaunchAgents/$LABEL.plist
sudo launchctl bootout system/$LABEL 2>/dev/null; sudo rm -f /Library/LaunchDaemons/$LABEL.plist
sudo rm -f /usr/local/bin/ztvrui
# 如不再需要配置与缓存：sudo rm -rf /usr/local/etc/ztvrui
```

---

## 5. Last Seen（最后在线）生效前提

> ⚠️ **请将运行控制器的这台 Mac 宿主机本身加入对应的 ZeroTier 网络**，并在成员列表中授权它，否则本机 `/peer` 接口无法及时感知其他节点的实时在线状态，Last Seen 会长期显示「从未」或不准确的时间。

```bash
sudo zerotier-cli join <网络ID>          # 例如 sudo zerotier-cli join 0123456789abcdef
# 然后在 ztvrui 的成员页授权本机节点（节点 ID 见 sudo zerotier-cli info）
sudo zerotier-cli listnetworks            # 状态应为 OK
sudo zerotier-cli peers                   # 能看到其他成员节点及其 LEAF 路径
```

工作原理：

- **数据来源**：后台每 30 秒调用本机 `GET http://127.0.0.1:9993/peer`，取每个节点 `paths[].lastReceive`（毫秒时间戳）中的最大值作为最近活跃时间；成员列表来自 `GET /controller/network/<网络ID>/member`。控制器宿主机自身恒为在线。
- **在线判定**：最近 3 分钟内收到过该节点的数据包 → 绿点「在线 / Online」；否则显示相对时间（如「5 分钟前」），鼠标悬停显示精确本地时间；无任何记录 → 「从未 / Never」。
- **物理 IP**：取自同一份 `/peer` 数据中该节点路径的 `address`（去掉端口），优先用 ZeroTier 标记为 `preferred` 的路径，否则用最近收到数据的路径。节点离线时显示最后已知地址（灰色）；只经由中继（relay）通信、或控制器宿主机自身时显示「-」。点击可复制，搜索框也能按物理 IP 过滤。
- **持久化**：节点离线一段时间后会从 `/peer` 中消失，因此最近时间和物理 IP 会缓存在内存，并写入与 `config.json` 同目录的 **`last_seen.json`**（最多每分钟写一次，服务停止时立即写入），重启后仍能显示离线节点的最后在线时间和最后已知地址。删除该文件即可清空历史。
- **接口**：`GET /api/network/<网络ID>/last-seen`（WebUI 登录令牌或 `X-API-Key`），ZeroTier 不可达或网络不存在时返回空结果，不会报错：

  ```bash
  curl -s -H "X-API-Key: <你的 api_key>" http://127.0.0.1:7000/api/network/<网络ID>/last-seen | python3 -m json.tool
  ```

---

## 6. 上游同步与补丁维护

### 6.1 自动同步机制

工作流 [`.github/workflows/sync-and-release-macos-arm.yml`](.github/workflows/sync-and-release-macos-arm.yml) 每天 **UTC 02:00（北京时间 10:00）** 运行，分为「每日同步」和「跟随上游发版」两部分：

**每日同步（每天都做，不发版）**

1. 获取上游 `TnZzZHlp/ztvrui` 默认分支最新 commit；
2. 在**干净的上游代码**上按顺序应用 `patches/*.patch`（每个先 `git apply --check` 预检）；
3. 没有冲突 → 将上游合并进本 Fork 默认分支，用 `scripts/export-patches.sh` 针对新上游刷新 `patches/` 并推送。这样上游一有冲突就能提前发现，不必等到上游发版。

**跟随上游发版（仅当上游发布了新的 GitHub Release）**

4. 读取上游最新的正式 Release（忽略草稿与预发布），例如 `v0.3.7`；若本仓库尚无 `v0.3.7-macos-arm64`：
   - 检出上游 `v0.3.7` 这个 tag 的代码，应用 `patches/*.patch`（同样先 `git apply --check`）；
   - 在 Apple Silicon Runner（`macos-latest`，校验 `arm64`）上编译并发布 Release **`v0.3.7-macos-arm64`**；
   - 附件：`ztvrui-macos-arm64.tar.gz` 与 `.sha256`；正文包含上游 Release 链接、与上一个版本之间的上游变更、已应用补丁与校验方法。
5. 上游没有新 Release 时只做同步，不编译、不发版；因此每个本仓库的 Release 都严格对应一个上游版本。
6. **任一环节有冲突** → 不发布，自动创建（或更新同名的）带 `upstream-sync-conflict` 标签的 Issue，列出失败阶段、冲突文件与报错摘要，本次运行标红。
7. 工作流内部传递的中间制品（Release 说明）只保留 1 天；编译产物只发布到 Release，不另存。

### 6.2 首次启用

1. Fork 仓库的 **Actions** 页面点击 *I understand my workflows, go ahead and enable them*（Fork 默认禁用 Actions，定时任务也需要启用）；
2. **Settings → Actions → General → Workflow permissions** 选 *Read and write permissions*（工作流已显式声明 `contents: write`、`issues: write`）；
3. 工作流文件需位于**默认分支**（定时触发只在默认分支生效）；若默认分支开启了保护规则，需允许 GitHub Actions 推送；
4. 可选：上游修改了 `.github/workflows/` 下的文件时，默认 `GITHUB_TOKEN` 无权推送这类合并，工作流会开 Issue 提示手动同步；如希望全自动，可添加名为 `SYNC_TOKEN` 的 Secret（具有 `repo` + `workflow` 权限的 PAT）。

### 6.3 手动触发构建

- 网页：**Actions → Sync upstream & release macOS ARM → Run workflow**。不勾选时与定时任务相同（同步 + 若上游有新 Release 则发版）；勾选 `force_build` 会把**上游最新 Release** 重新编译发布一次（例如补丁更新后），Tag 为 `<上游tag>-macos-arm64-r<运行编号>`；
- 命令行：

  ```bash
  gh workflow run sync-and-release-macos-arm.yml -R moosetk/ztvrui -f force_build=true
  gh run watch -R moosetk/ztvrui
  ```

### 6.4 收到补丁冲突 Issue 后如何处理

```bash
git clone https://github.com/moosetk/ztvrui.git && cd ztvrui     # 已有本地仓库则 git switch main && git pull
git remote add upstream https://github.com/TnZzZHlp/ztvrui.git 2>/dev/null || true
git fetch upstream

git merge upstream/main            # 按 Issue 中列出的文件解决冲突，然后 git add <文件> && git commit
scripts/export-patches.sh          # 重新生成 patches/，并对上游基线自检（git apply --check 全部通过才会输出 OK）
git add patches && git commit -m "chore(patches): refresh against upstream $(git rev-parse --short upstream/main)"
git push
```

然后手动运行一次工作流（6.3），成功后关闭该 Issue。

补丁相关脚本：

| 脚本 | 作用 |
| --- | --- |
| `scripts/export-patches.sh [--base <ref>] [--fetch]` | 把 Fork 中修改 `backend/`、`frontend/` 的提交在上游基线上重放并导出为 `patches/*.patch`，同时写入 `patches/BASE`，最后自检 |
| `scripts/apply-patches.sh <上游目录> [patches目录]` | 对干净的上游检出逐个 `git apply --check` 预检 + `git am` 应用，失败时输出冲突文件 |
| `scripts/build-macos-arm.sh [--src DIR] [--package]` | 本机 / CI 一键编译 macOS ARM 二进制并打包 |

> 只有 `backend/` 与 `frontend/` 的改动会进入补丁；`scripts/`、`patches/`、`.github/`、本文档等属于 Fork 自有文件。新增功能时请保持「一个功能一个 commit」，导出的补丁会一一对应。
>
> 如果上游吸收了 Fork 的某些改动（例如 v0.3.7 收入了 Last Seen），合并上游时让 `backend/`、`frontend/` 采用上游版本，把仍需要的 Fork 改动在合并后重新提交，并把合并提交的完整 SHA 写入 `patches/SINCE`。导出脚本只会重放该提交之后的 Fork 提交。

---

## 7. 常见问题

- **页面提示 502 / ZeroTier API error**：`zerotier.auth_token` 错误或 ZeroTier 未运行，按 3.3 用 `curl` 验证。
- **启动报错 `no readable authtoken.secret was found`**：`auth_token` 留空但运行用户读不到 token 文件，改用方式 A 或复制用户副本（3.1）。
- **忘记管理员密码**：`sudo /usr/local/bin/ztvrui -c /usr/local/etc/ztvrui/config.json reset-password`，按提示输入两次新密码，然后重启服务（4.4）。
- **端口被占用**：`lsof -nP -iTCP:7000 -sTCP:LISTEN` 查看占用进程，或修改 `listen`。
- **Last Seen 全部显示「从未」**：确认宿主机已加入并授权该网络（第 5 节），稍等 30 秒后刷新。
- **launchd 服务不断重启**：查看日志（4.4），常见原因是配置文件路径或权限错误。
