# Skyward for Xiaomi 12 Pro (zeus)

小米 12 Pro（`zeus` / 2201122C / SM8450 / `taro`）的 [Skyward](https://github.com/kirklin/skyward) 移植。

> **第一次来先看：[docs/文件说明.md](docs/文件说明.md)** —— 每个文件是干什么的、该刷哪个、刷错会怎样。
> 全部文档（永久保留，不要删除/替换）：[docs/README.md](docs/README.md)。
> 想修 WLAN 11 秒？看 [docs/vendor_boot补丁教程.md](docs/vendor_boot补丁教程.md)。
> 想自己编译？看 [docs/源码补丁教程.md](docs/源码补丁教程.md)。
> 想改自动旋转或做带它的镜像？看 [docs/自动旋转说明.md](docs/自动旋转说明.md)。

## 现在是什么

| 项 | 值 |
| --- | --- |
| 上游 | `kirklin/skyward` **v0.5.0** |
| 叠加 | diting 的 WLAN 预热/已保存网络，加上 zeus 0.5.1.x：边缘返回、安装加速、模块管理、KernelSU/Magisk/FolkPatch Root 管理、AVB 页面、预测性返回、记住密码、ART 清理、安装看门狗等 |
| 实测系统 | `OS4.0.0.44.XPBCNXM`（zeus，A/B，slot a） |
| WLAN | 原厂 `cnss2` 会等 modem DMS 约 11 秒；用 `tools/patch_vendor_boot.py` 给自己机器的 vendor_boot 打补丁后，开机约 15 秒可上网 |

## 0.5.2.1 改了什么

- **宽屏侧边栏**：横屏宽屏时左侧 Home 菜单、右侧详情；Root 管理/AVB/FolkPatch 都已接入。
- **自动旋转**：设置 → 息屏时间下方，打开后界面跟随握持方向（竖屏、顶端朝左、顶端朝右），带转动动画，切换时立即生效。进入 recovery 约 15 秒后开始生效。详见 [docs/自动旋转说明.md](docs/自动旋转说明.md)。
- **页面高度**：高级页六行完整；长页恢复底部回弹。
- **完整源码**：仓库 [`source/`](https://github.com/nimazhale741/skyward-zeus/tree/main/source)。

## 0.5.1.7 改了什么

- 兼容 0.5.1.4/0.5.1.5 旧解析器：ramdisk 改为 1 MiB 一块的 LZ4 legacy。
- 旧 `FrameDecoder` 已验证能完整解开 0.5.1.7 镜像。
- 手机在 0.5.1.4/0.5.1.5 可直接更新到 0.5.1.7，不需要 fastboot。

## 0.5.1.6 改了什么

- 修「更新 Skyward」仍失败：LZ4 压缩块上限从 8 MiB 放宽到 16 MiB，实测块 8,416,422 字节。
- 独立验证 0.5.1.6 镜像 14 个 LZ4 块全部解开，输出约 113.9 MB。

## 0.5.1.5 改了什么

- **更新 Skyward 不再安装失败**：LZ4 legacy 大块 ramdisk 逐块解码，82 MB 镜像校验通过。
- APK 已最新不再提示下载：比较已安装 APK 的 versionCode。
- 恢复/写入完成卡片重新进入页面时清掉。
- APK 开机安装脚本：写日志、等启动完成、重试 3 次，成功才删除自己。

## 0.5.1.4 改了什么

- 安装不再因 recovery 识别失败（`BlockTooBig`）而中止；读不出来只记录原因。
- 解锁状态改读 `ro.boot.flash.locked` / `ro.boot.verifiedbootstate`，不再误报“已锁定”。
- Root 检测改用 `magisk.db`、`ksud`、`/data/adb/ap/ori.img`，残留目录不算安装。
- FolkPatch 状态以 boot 实际补丁为准；重刷 ROM 后显示“APK 已安装，内核未修补”。
- 返回 Root/FolkPatch/KernelSU/Magisk 页面时重新读取状态。
- 自动修补支持 zip 安装脚本，并在修补前检查 boot 里是否已有 Magisk/KernelSU。
- FolkPatch 在线更新：APK 下载、解出 kpimg/kptools、安装到 Download/开机脚本、删除 APK。

## 0.5.1.3 改了什么

- **Root 管理**：首页 → Root 管理，支持 KernelSU、Magisk、FolkPatch，装/恢复、模块管理、刷机后自动修补。
- **FolkPatch**：空 SuperKey + 管理器签名授权，不需要抄 key；kpimg 0.13.9；在线检查版本、下载 APK（GitHub 加速、续传、SHA-256）。
- **AVB 页面**：两个开关（关闭要二次确认）、vbmeta 备份/写回/删除；说明文字分列列表上下。
- **首页布局**：清除数据下面是 Root 管理、AVB 校验；高级里不再有模块管理。
- **0.5.1 功能线**：WAL 修复、记住密码、自动解密、ART 清理、密码错误本地化、安装后关 AVB、安装看门狗、update_engine 收尾、下载删除、文件排序、预测性返回、双击亮屏、震动强度。

## 我该刷哪个？

| 我想要 | 用哪个文件 | 刷到哪里 |
| --- | --- | --- |
| 用上 Skyward recovery | `skyward-v0.5.2.1-zeus.img`（release） | `recovery_a` |
| recovery 里“更新 Skyward” | `skyward-v0.5.2.1-zeus-OS4.0.0.44.XPBCNXM.zip`（release） | 不刷，放手机里给更新用 |
| 修 WiFi 那 11 秒 | **用 `tools/patch_vendor_boot.py` 打自己机器的 vendor_boot** | `vendor_boot_a`（打完后） |
| 自己编译 | `patches/0001-diting-0.5.0.patch` + `scripts/setup.sh` | 不刷 |

**release 里不再提供现成的 vendor_boot 镜像**：它和系统版本绑定，跨版本刷会出问题；请用工具按自己机器打。

## 目录

```
devices/zeus.toml            设备配置
patches/0001-diting-0.5.0.patch  相对上游 v0.5.0 的源码补丁
scripts/setup.sh             拉 v0.5.0、打补丁、放配置
scripts/pack-zeus.sh         把编译产物打成 100 MiB recovery 镜像
scripts/release-zeus.sh      编 + 打包 + 压 zip + 发布
tools/patch_vendor_boot.py   给任意 zeus 的 vendor_boot 自动打 cnss2 补丁
docs/文件说明.md              每个文件/每个 release 资产是干什么的
docs/源码补丁教程.md          补丁怎么用、怎么编
docs/vendor_boot补丁教程.md   vendor_boot 补丁怎么打、怎么刷、怎么回滚
docs/WLAN-DMS修复.md          11 秒的原理
```

## 构建（简版）

```bash
./scripts/setup.sh
cd upstream
export PATH="$HOME/.cargo/bin:$PATH" ANDROID_NDK_HOME=${ANDROID_NDK_HOME:-/opt/android-ndk-r28c}
cargo ndk -t arm64-v8a --platform 30 build --release -p skyward
RUSTFLAGS="-C target-feature=+crt-static" cargo ndk -t arm64-v8a --platform 30 \
    build --release -p skyward-system-init --target-dir target/system-init
cargo build --release -p skyward-pack
cd ..
./scripts/release-zeus.sh v0.5.1.1 OS4.0.0.44.XPBCNXM
```

完整说明见 [docs/源码补丁教程.md](docs/源码补丁教程.md)。

## 刷入（recovery）

```powershell
adb reboot bootloader
fastboot flash recovery_a "skyward-v0.5.2.1-zeus.img"
fastboot set_active a
fastboot reboot
# 等约 35 秒系统起来后
adb reboot recovery
```

刷前先备份：`dd if=/dev/block/by-name/recovery_a of=/sdcard/recovery-backup.img bs=1M`（recovery 里 adb 直连即 root）。

## 已知行为

- 重启菜单里的 **用户空间 fastbootd**（或 `adb reboot fastboot`）可用：进入后 `fastboot devices` 能看到设备。
- **rec 内在线更新**：检查与下载默认走 `v4.gh-proxy.org`（快），失败自动换 `gh-proxy.com`，再失败直连 GitHub；下载后仍校验 SHA-256。
- **WLAN 默认开**：芯片后台预热，未打 vendor_boot 补丁时约 26 秒就绪，打了约 15 秒；就绪后自动起 supplicant、连已保存网络（实测 17 秒拿到 IP），不用点开关。
- **ZIP 安装**：支持 Android OTA/updater-script 的 zip（含 ROM 包）；Magisk 模块的安装仍请在系统里做，但 recovery 的模块管理可以启用/禁用/删除已装模块。
- 界面语言跟随系统（15 种）。

## 许可

上游 GPL-3.0，本移植同样按 GPL-3.0 发布，见 `LICENSE`。
