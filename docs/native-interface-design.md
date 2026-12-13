# 原生界面设计任务

在「新建任务」选择 AI 任务，将「交付类型」设为「界面设计」。填写原项目目录、设计需求、目标用户、使用场景、设备与分辨率及品牌风格。Linux 首批验收使用本机执行器，Auto Monitor 通过 Bubblewrap 限定角色的文件访问范围。

1. Reviewer 只读核对需求与项目。方案列明页面、缺少的信息、派单和独立验证。用户在需求页确认方案后开始制作。
2. 界面设计角色交付信息架构与页面清单、用户流程和逐页的两至三个低保真备选方案。Reviewer 审查图纸后，用户在「查看待签收模块」预览并选定方案。
3. 角色按所选方案完成高保真图纸、逐页交互说明、Design Tokens 和组件清单。交互说明涵盖默认、悬停、焦点、禁用、加载、空态及错误态。内置检查验证中间派单的写入范围和图纸格式，并保存候选及检查回执。
4. Reviewer 在完整交付的只读验证通过后，集中审查关键流程、界面一致性、可访问性和交互状态。用户签收该候选后，Auto Monitor 将图纸写回原项目。已交付文件可在「设计图纸」查看。

新任务的独立 Reviewer 审查集中在备选方案和最终交付。中间派单以 Auto Monitor 客观检查记录入档，已有阻塞问题仍须核对处理。已经建立检查点的设计任务沿已保存的审查流程继续。

## 交付目录

```text
design/
  信息架构与页面清单.md
  用户流程.mmd
  方案对比.md
  设计规范.md
  组件清单.md
  <模块>/<页面>/
    交互说明.md
    方案A/线框/<模块>-<页面>-v1.svg
    方案B/线框/<模块>-<页面>-v1.svg
    <所选方案>/视觉/<模块>-<页面>-v1.svg
```

流程图也支持 SVG，高保真可选择 PNG。对比文档说明各方案在信息密度、可访问性、与现有界面一致性方面的取舍。设计角色的项目写入范围为任务 worktree 的 `design/`。独立验证无项目写权限。内置 `design:artifacts` 检查绑定实际候选树，核对图纸格式、目录结构、备选方案和最终交付清单。

## 项目目录与历史

「选择目录」中可按名称或路径片段检索当前目录下的项目。搜索逐批填充索引，使用「刷新索引」重扫。任务列表右键或按 Shift+F10 可查看和打开已登记的项目目录、当前任务工作副本。

已有 Git 仓库使用原仓库的 worktree。普通目录使用应用数据目录中的私有快照及 worktree，并在交付后记录经过验收的项目版本。「项目版本记录」可以查看历史、将版本恢复到独立工作副本。Linux x86_64 便携包带应用私有 Git，Git 子命令由程序调用，用户无需将 Git 安装到 PATH。

## 原生接口

| 操作 | 请求字段 | 返回结果 |
| --- | --- | --- |
| 新建 AI 任务 | `agent.task_type: "design"`，`agent.design_brief` 包含 `audience`、`scenarios`、`devices`、`brand` | 任务编号及可独立管理的工作副本 |
| `POST /api/service/project-directory-search` | `path` 为绝对目录，`query` 为名称或路径片段，`refresh` 可选 | `directories`（最多 60 项）、`indexed`、`indexing`、`limited` |
| `POST /api/tasks/<编号>/task-directory` | 可选 `open: "project"` 或 `"workspace"` | 已登记的 `project` 和 `workspace` 路径 |
| `POST /api/tasks/<编号>/approve-module` | `revision`，备选方案签收时还需 `design_option`，可选 `resume` | 签收版本与续跑请求状态 |
| `POST /api/tasks/<编号>/design-preview` | `path` 与已签收或待签收的 `revision` | 文件格式及 Base64 图纸内容 |
| `POST /api/tasks/<编号>/design-artifacts` | 空对象 | 已交付图纸的 `revision` 和 `artifacts` |
| `POST /api/service/project-history` | 项目绝对 `path`，恢复时加 `action: "restore"` 与 `commit` | 项目版本列表或独立恢复副本路径 |
