# NOTICE

`qexed-pumpkin-worldgen` 是 `Pumpkin-MC/Pumpkin`（`https://github.com/Pumpkin-MC/Pumpkin`）的世界生成代码 fork。

- Fork 基线提交：`731287dd6026db5f6c08bdb7b02aa05897bc4307`
- 上游版本：`0.3.0+26.4.1-26.70`
- 上游许可证：GNU General Public License v3.0 only（`GPL-3.0-only`），全文见根目录 `LICENSE`

## 复制的 crate 与许可证

| crate | 上游许可证声明 |
|---|---|
| `pumpkin-codecs` | `GPL-3.0-only`（workspace） |
| `pumpkin-config` | `GPL-3.0-only`（workspace） |
| `pumpkin-data` | `GPL-3.0-only`（workspace） |
| `pumpkin-datafix` | `GPL-3.0-only`（workspace） |
| `pumpkin-nbt` | `GPL-3.0-only`（workspace） |
| `pumpkin-util` | `GPL-3.0-only`（workspace） |
| `pumpkin-world` | `GPL-3.0-only`（workspace） |
| `pumpkin-worldgen-api` | `MIT OR Apache-2.0`（crate 清单内声明） |
| `pumpkin-worldgen-math` | `MIT OR Apache-2.0`（crate 清单内声明） |

各 crate 的原始版权归属与 `Cargo.toml` 声明原样保留；组合作品整体按 `GPL-3.0-only` 分发。

## 新增代码

- `crates/qexed-pumpkin-worldgen`：qexed 团队原创（© qexed contributors），同样按 `GPL-3.0-only` 发布，以保持与本 fork 组合分发时的许可一致性。

## 游戏资源

`assets/` 下的官方 26.4.1 数据包由 Mojang 官方 server jar 提取，翻译/测试/转换资源来自上游仓库；相关游戏资源版权归 Mojang Studios / 上游贡献者所有，不因本仓库的代码许可证而改变。见 `assets/NOTICE.md` 及各子目录说明。
