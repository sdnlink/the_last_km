# 统一执行页面、末尾错误与单操作按钮

候选基线2d9e4e6，实际源码和测试摘要见candidate.json。四阶段文件在docs/design/process-error-tail，独立审核原文在本目录。生产改动仅web/workspace-ui.js、supervision-ui.js、style.css；不改流水线、任务存储、预算或角色检查。

执行三视图菜单已删除，步骤和结论在同一个列表中，失败区是列表的最后一个li，保留完整原因与恢复条件。新步骤插在错误前。完整日志和原审查面板通过同页“查看完整输出”展开，聊天记录继续沿原节点挂载。普通运行记录最多80项，原完整日志入口继续保留。唯一跟随器控制主滚动区，暂停后输出不强制拉到底，长错误保留内部滚动。

输入工具栏只有一个操作按钮：有效草稿显示绿色发送；无草稿且任务或回复运行中显示红色停止。停止优先取消当前回复，否则停止任务。停止失败在后续成功读取后仍可见，重试停止或发送时清除。发送期间新输入的草稿保留。停止模式不受发送所需revision或只读条件误禁用。

## 验证范围

- final-tests.log：真实Chrome专项、增量聊天回归与原生Web HTTP聊天端到端验收；含1100/390宽、560矮窗口、真实上下wheel、错误区内部wheel、日志按钮键盘聚焦/Enter、PageUp、Shift+Enter、合成IME事件不发送（未验收真实系统输入法完整流程）、空忙Enter不发送、会话/可见性恢复及暂停后的输出。模拟transport仅用于停止错误和并发边界，不宣称真实停止接口全路径端到端覆盖。
- js-coverage.json：当前源码严格匹配V8原始样本（v8-final.tar.gz），workspace增改映射29/29、supervision25/25，合计54/54。测量点为新增行首非空白字符的最内V8 range，不代表分支或每个子表达式100%。CSS通过布局和操作断言验证，未声称V8覆盖CSS。无Rust源码变动。
- web-build.log、desktop-build.log：离线原生构建，未使用Docker。embedded-assets.json核对三个源文件Brotli资产与core内字节，以及便携包摘要。
- native-ui3.log、native/top.png、bottom.png、draft.png：隔离Xvfb和独立任务数据，实际系统WebKit窗口操作，确认步骤与错误同页、上下滚轮和单发送箭头。native-bundle目录的滚轮前后截图为黑屏，只有最终draft截图显示页面，仅确认单文件发行程序独立启动显示成功，不计作滚轮或输入通过；滚轮和输入实证来自直接原生launcher及Chrome。host-glibc.txt记录宿主2.28，standalone-help.log为独立包帮助入口。运行库随包交付，不替换宿主glibc。图形日志有dconf只读、会话总线及portal FUSE挂载警告，未掩盖或称其为全环境兼容通过。

## 保留失败与限制

frozen-objections.log保留4项旧冻结测试失败，frozen-test-objections.json逐项说明：旧attachMenu多视图、直接flex子项flexShrink=0和空忙submit选择器已与用户新要求冲突。原测试未修改，另增符合新需求的测试并保留有效回归断言，不宣称全仓绿色。

unified-test.log最初reading失败把浏览器scroll anchoring的37px补偿当成强制跟随；新断言先确认会话恢复到100，再比较可视锚点。supplement.log的visibleStable原失败相反：在选中更前步骤作为锚时scrollTop保持137，聊天几何增加37；该路径改成恢复前后scrollTop不变且跟随暂停，记录在visible-debug.log。两个观察都保留原始失败，不重标旧日志。

不覆盖全仓、全分支、真实模型服务或用户task-4的恢复成功，也未更改用户当前运行程序。当前修复的原生验收使用复制的独立测试数据，SDK/App业务通过与本次UI验收无关。
