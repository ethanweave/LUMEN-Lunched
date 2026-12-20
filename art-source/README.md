# 场景资源生成源码

`public/art/` 中的三张场景由这里的 Three.js 体素场景程序在本地渲染生成，不依赖在线图片服务。

```powershell
pnpm install
pnpm render
```

默认使用 Windows 自带的 Microsoft Edge 无头模式渲染；如 Edge 安装路径不同，可设置 `EDGE_PATH` 后运行。脚本会在当前目录输出 2560×1440 PNG：

- `aetheris-hero.png` → 主页 / 暮光山谷
- `frostridge-aurora.png` → 霜脊雪原
- `redrock-canyon.png` → 赤岩原野

渲染为不透明 PNG；发布到 `public/art/` 前会压缩为高质量 JPG。
