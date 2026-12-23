# 时间轴输出格式统一

用户确认保留时间轴，统一文字、状态和展开详情。候选基线cd649c0；仅workspace-ui.js及style.css生产变动，不改后端、日志存储、预算、任务现场或单输入按钮。

普通记录与角色结论采用相同预览字号；160字预览加省略号，展开保留全文。命令预览显示中文状态、Shell和命令首行；展开后命令/输出分别为具名可聚焦pre，退出码单列保留0，未知退出码不显示空标签。同source与scope的命令ID原位更新，保留time、open、焦点和pre阅读位置。无ID按绝对行offset区分，不推断两条相同命令为同一次；不同source/turn/reset隔离。非agent仍保留旧末80行显示窗口，但所有增量行先识别turn标记；旧历史与末尾错误不删除。

format-final5.log为5项真实Chrome专项，regression2.log为原有11项统一流回归。专项直接构造事件，不宣称实际命令执行器全链路。覆盖宽窄状态/稀疏更新、无ID/分块/重读/多scope、80裁剪、多source/非agent大批次、长正文、纯文本安全、详情焦点/open/阅读位置以及真实wheel/键盘。V8原始样本归档和js-coverage.json记录57/57生产增改映射行首测量点命中，非分支/每个表达式/全仓覆盖；CSS由实际样式和操作断言验证。

滚动边界原失败format-final3/4及boundary-debug原日志保留。窄屏单次wheel将pre底部2598修正为2597且尚未交接；测试准备增加主feed可滚空间，并连续3次wheel检查持续操作后的上下交接，未改生产实现。原5专项与最终5专项的区别仅补充测试边界及取样准备，不重新标注旧失败为通过。

regression.log和desktop-build.log在部分执行后退出143，保留中断记录；通过结论只基于regression2及desktop-build2完整结束。源码/测试摘要见candidate.json，当前资产Brotli与发行core绑定见embedded-assets.json。离线原生构建不使用Docker，不替换宿主glibc。

native目录是独立复制测试任务和合成日志的系统WebKit冒烟，不能称为业务SDK/App验收。top截图显示成功/失败中文状态及唯一命令行，展开截图显示输出及退出码。实际键盘/内部wheel能力按可见前后截图与日志的观察范围记录，Chrome专项承担确定性断言。图形日志有dconf只读、portal/会话总线警告；旧脚本PageDown键名无效，已保留并改用X11 Next补测。不宣称跨系统或全部桌面集成通过。未修改已有冻结测试，本任务未跑全仓测试。
