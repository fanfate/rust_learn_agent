# plan_v1_1.md · V1 阶段 1 结账（可观测 + 可重复）

> 建立：2026-11-12　｜　范围：`plan_v1.md` §3 阶段 1
> 基线（实测 2026-12-04）：`cargo test` **54 passed**（tool 43 / agent 8 / model 3）· `cargo clippy --all-targets` **0 warning** · `cargo fmt --check` **clean**
> 阶段 1 已结账：代码 HEAD `84f0ea3` + 本次提交（REPL + 历史回滚不变量 + 本文件）。
> 本文件只记「阶段 1 已发生的事实」+「下一阶段的设计定稿」。路线与判据仍在 `plan_v1.md`，不重复。

---

## 0. 阶段 1 交付了什么

| # | 件 | 状态 | 落点 |
| --- | --- | --- | --- |
| 1 | `Usage` 进 `ChatResponse` | ✅ | `model.rs:363` / `:367` |
| 2 | `RunReport` + `total_info()` | ✅ | `model.rs:393` / `agent.rs:160` |
| 3 | 假 client（离线测循环控制流） | ✅ 8 条用例 | `agent.rs:215` 起 |
| 4 | 截断（`finish_reason == "length"`）处理 | ✅ 顺带 | `agent.rs:73` / `:90` / `:162` |
| 5 | 真跑验收（16 步 / 21 次调用跑通） | ✅ | `data/session-20261120-174022.430.log`（§1.5） |
| 6 | 验收入口移出库（库内不再有 `println!`） | ✅ | `examples/check_new.rs`（35 行） |
| 7 | 日志会话化：一会话一文件 + 时钟统一 UTC | ✅ | `log::session_log_path()`（`log.rs:158`） |
| 8 | `Agent<'a, C>` 抽象（§3 落地） | ✅ | `agent.rs:18` 四字段 / `:26` `new` / `:37` `run` / `:51` `run_inner` / `:184` `reset` |
| 9 | REPL 回路（`/` 分流 · 大小写不敏感 · 未知命令不执行） | ✅ | `main.rs:25` `repl()` / `:70` `read_blocking()` |
| 10 | 历史形状不变量（`run()` 失败回滚到 `mark`） | ✅ 顺带 | `agent.rs:43-47` |

**验收判据对照**（`plan_v1.md` §3 的四条机械判据）：本阶段达成「可观测」（`Usage`/`RunReport`）、「可重复」（离线 8 条用例）、「可交互」（REPL 多轮实测 5 轮）。**阶段 1 结账。**

---

## 1. 已完成项的定稿理由

### 1.1 `LlmClient` trait（替换实现的 seam）

```rust
pub trait LlmClient {
    fn chat(&mut self, messages: &[Message], tools: &[WireTool])
        -> impl Future<Output = anyhow::Result<ChatResponse>> + Send;
}
```

- **位置**：`llm.rs:47`，`impl LlmClient for OpencodeGoClient` 在 `:55`（impl 里照常写 `async fn`，这是编译器建议的脱糖）。
- **实测**：`pub trait` + `async fn` 会触发 `async_fn_in_trait`（warn-by-default）⇒ 直接破坏"clippy 0 warning"基线。脱糖成 `impl Future + Send` 可避开，且把 `Send` 写进契约。
- **`&mut self` 的理由**（按强度排序）：
  1. `&mut self` 让 `+ Send` 与普通字段同时成立。**实测反例**：`&self` + `RefCell` + `+ Send` 不编译 —— `error: future cannot be sent between threads safely ... & references cannot be sent unless their referent is Sync`。
  2. LLM 客户端现实中是有状态的（重试计数、token 刷新、会话 id 轮换），`&mut self` 不撒谎。
  3. 假 client 不需要 `RefCell`/`Mutex` 任何一层。
- **代价**：禁止并发调用。但并发只在「并行工具执行 / 子 agent」时有意义，两者均在 `plan_v1.md` §9 的「不做」里；真需要时改 `&self` + `Mutex`，只有两个 impl 要动。
- **不能 `dyn`**：`impl Future` 返回 ⇒ 非 dyn-compatible。V1 不需要运行期换实现，静态分发即可（也避开此前撞过的 E0038）。

### 1.2 假 client（`Scripted`）

- **位置**：`agent.rs:221`，与 8 条用例同在 `#[cfg(test)] mod test`（`agent.rs:215`）。
- **形态**：`VecDeque<ChatResponse>` + `seen: Vec<Vec<Message>>`（每次调用收到的历史快照）。选 `VecDeque` 是因为 `pop_front()` 一个词说清 FIFO；将来回放长录制时也不会踩 `Vec::remove(0)` 的 O(n²)。
- **脚本耗尽**：返回 `Err("脚本耗尽于第 N 次调用")`，不用 `panic!` —— `.unwrap()` 一样会红，但文案能被断言。
- **构造 helper**：`resp(finish, message)` → `say(text)` / `call(id, name, args)` / `calls(&[(id, name, args)])` / `bad_call(id)`，测试体因此塌成几行。
- **`seen` 是核心**：它是唯一能钉住「对话结构」的断言载体，且阶段 2 裁剪的不变量测试（`tool_call_id` 不得悬空）直接复用它。

覆盖矩阵（实测，`cargo test -- --list`）：

| 用例 | 分支 | 关键断言 |
| --- | --- | --- |
| `test_loop_answer_only` | 无 tool_calls ⇒ 收尾 | `steps==1`、`finished`、`seen[0].len()==2`（system+user） |
| `test_loop_call_success` | 工具执行成功 | `executed==1`、`seen[1]` 末条非 `Error` |
| `test_loop_multi_calls` | 一轮两个调用 | `seen[1].len()==5`、id `"1"` 成功 / `"2"` 报错、`requested=2 executed=1` |
| `test_loop_tool_unknown` | `from_name` 失败 | 末条 `Tool` 含 `"未找到符合的工具"`、`executed==0` |
| `test_loop_tool_arg_err` | `parse_kind` 失败 | 参数用非法 JSON（`payload()` 不解析 JSON，实测 `model.rs:37`） |
| `test_loop_tool_run_err` | `Executor::run` 失败 | `executed==1` —— 钉住「executed 含执行报错」的口径 |
| `test_loop_unsupported_call` | `payload()` 失败 | `function: None` ⇒ 不支持的类型 |
| `test_loop_step_over` | 步数耗尽 | `!finished`、`finish_reason==Some("tool_calls")`、`seen.len()==2` |

**未覆盖**：`bail!` 两条输入契约（`choices` 空 / 非 assistant message），见 §4 #3。

### 1.3 截断处理

- `is_truncated` 只提取一次（`agent.rs:98`），两个分支都要，但**含义不同**：
  - 无 `tool_calls` ⇒ 回答被切了 ⇒ 不能宣称"任务完成"；
  - 有 `tool_calls` ⇒ 参数可能是半截 JSON ⇒ **不执行**，回一条 `Error` tool 消息让模型重发（`agent.rs:115`）。
- `total_info()` 三终态（`agent.rs:203`）：`finished && !truncated` / `truncated` / `!finished`。
- 副产品：截断时 `executed` 保持 0 而 `requested` 照常累加 ⇒ **`requested > executed` 成为「本次被截断跳过」的诊断信号**，不必新增字段。
- 参考（实测 pi `bundle/chunks/chunk-VEJDBY3O.js`）：`message.stopReason === "length"` 时走 `failToolCallsFromTruncatedMessage`，一个都不执行，文案 `"...arguments may be truncated. Re-issue the tool call with complete arguments."`。
- 参考（实测 pi `chunk-MMDXLZVS.js`）：`length` 有**两种成因**，用 `isRecoverableLength = stopReason==="length" && maxOutput>0 && usage.output < maxOutput` 区分 —— 输出没撞上限 ⇒ 是**上下文溢出** ⇒ 压缩后重试一次。**我们当前不具备该判据**：`ChatRequest` 一个采样参数都不发，`maxOutput` 对我们未知。

### 1.4 修掉的真 bug：最后一条 assistant 消息没进历史

原代码在 `tool_calls.is_empty()` 分支里 `break` 早于 `messages.push(...)`，导致模型最后那句回答**从不进入对话历史**。REPL 一做就会撞上「第二轮历史断头」。现在 `messages.push(resp.choices.swap_remove(0).message)` 在 `break` 之前（`agent.rs:106`）。

### 1.5 真跑验收（2026-11-20，`cargo run --example check_new`）

```
[+  44.048s] 任务结束 : 输出结束。步数 16 步。 工具调用 21 次，总消耗 82430 tok,
prompt 76679 tok (cached 72960), completion 5751 tok (reasoning 2243).
```

实测确认（这三条**假 client 证不了**）：

| 观察 | 结论 |
| --- | --- |
| `cached` / `reasoning` 真实上报 | `Usage` 里那两个 `Option` 不是猜的字段 |
| `82430 == 76679 + 5751` | `total_info` 现算 `prompt + completion`、不累加 `total_tokens` 的决定成立 |
| `工具调用 21 次`（无括号） | `requested == executed` ⇒ 「只在异常时加括号」在正常路径上静默 |

工具分布：`run_command 7` / `write_file 5` / `read_file 4` / `list_files 4` / `edit_file 1` = 21（44 秒 / 16 步，均值 1.3 次调用每步）。

**没覆盖到的三条**（正好说明假 client 的价值）：截断 0 次、`Error :` 0 条、落盘 0 次（8000 字节上限未撞）。**真跑跑的是 happy path，异常路径完全依赖 §1.2 那 8 条离线用例。**

**由真数据得出的判据修正**：`cached / prompt = 95%` ⇒ 阶段 2 裁剪的主收益是「防溢出」而非「省钱」，主判据不能用 token 降幅（见 §4 #10）。

### 1.6 多轮实测（2026-12-04，REPL 连跑 5 轮）

| 轮 | 任务 | 步 | 工具 | prompt | cached |
| --- | --- | --- | --- | --- | --- |
| 1 | 你能为我做什么 | 1 | 0 | 1082 | 0 |
| 2 | 看下沙箱下有什么文件 | 6 | 5 | 10078 | 8960 |
| 3 | 同上 | 4 | 3 | 11213 | 9472 |
| 4 | 同上 | 9 | 8 | 13052 | 11776 |
| 5 | 同上 | 3 | 2 | 10322 | 7808 |

1. **`cached` 跨轮单调上升 0 → 11776** ⇒ 命中前缀缓存的是前几轮历史 ⇒ `Agent.messages` 的多轮传递**实测成立**。
2. **`prompt` 是「本轮各步之和」，不是上下文大小**（每步都重发完整上下文再累加）。要看真实上下文曲线必须用**每步** usage；`RunReport.usage` 已有该数据，`total_info()` 只打总和 ⇒ 峰值一行可得：`r.usage.iter().flatten().map(|u| u.prompt_tokens).max()`。
3. **同一任务连跑 4 次，模型每次都重新探索**（工具调用 5/3/8/2，无一次说「上一轮已看过」）⇒ **推断**（4 样本，非结论）：模型不怎么复用旧历史 ⇒ 阶段 2 裁剪的「信息损失」可能小于预期。检验法：裁完再跑同一任务，看步数 / 工具数是否变化。

### 1.7 平台坑（实测 Windows 控制台）

| 现象 | 事实 |
| --- | --- |
| **Ctrl-D 不是 EOF** | 只显示 `^D`，`read_line` 不返回 0。EOF 是 **Ctrl-Z + 回车**（或 stdin 重定向读完）⇒ `None => break` 只在管道 / 重定向下生效，**交互终端里 `/exit` 才是主出口** |
| **Ctrl-C 杀进程** | `cargo run` 报 `exit code: 0xc000013a`（`STATUS_CONTROL_C_EXIT`）。`Logger::Drop` 不会执行（Drop 跑不到信号终止路径）⇒ 日志缺「未正常结束」那行 |
| **但日志尾部不丢** | `log.rs:24` 的 `file: Option<File>` 是**无缓冲裸 `File`**，`writeln!` 直落 OS。若写成 `BufWriter<File>` 就会丢 |
| **未知命令曾被执行** | 修前输 `/Q`（大写）落进任务分支 ⇒ **一次真实 API 调用 + 122B 垃圾日志**。现规则：`/` 开头一律命令，未知只报错不执行 |

---

## 2. 现状事实（供后续引用）

| 项 | 值 |
| --- | --- |
| `src/*.rs` 行数 | 2830（`agent 633` / `tool 1310` / `model 452` / `log 163` / `llm 91` / `config 96` / `main 79` / `lib 6`）＋ `examples/check_new.rs` 35 = 2865 |
| `Agent<'a, C>` | `agent.rs:18`，四字段（全私有）：`client: &'a mut C` / `messages` / `tools` / `tool_exec`；`new` `:26` · `run` `:37` · `run_inner` `:51` · `reset` `:184` |
| `run_agent` 签名 | `agent.rs:189`，一行 wrapper：`Agent::new(client, root)?.run(task, max_steps, sink).await`（`examples/check_new.rs` 用） |
| `RunReport` | `model.rs:393`，6 字段：`steps` / `tool_calls_requested` / `tool_calls_executed` / `finished` / `finish_reason` / `usage: Vec<Option<Usage>>` |
| `is_truncated` | `agent.rs:98`（run 内）/ `:203`（`total_info` 内重新判断，因为 `finish_reason` 已被 `take()` 走） |
| `#[cfg(test)]` | `agent.rs:256` / `tool.rs:685` / `model.rs:402` |
| `main.rs` | 79 行：`main`（setup）+ `repl()`（`/` 分流）+ `read_blocking()`（`print!` 后必须 `flush`，`n == 0` ⇒ `None`）；`MAX_STEPS = 50` 为 const，不开 REPL 命令 |
| 验收入口 | `cargo run --example check_new`（`examples/check_new.rs`，含两条硬编码任务） |
| 日志路径 | `log::session_log_path()`（`log.rs:158`）⇒ `data/session-<UTC时间戳>.log`，一会话一文件 |
| `Logger.start_wall` | `Option<DateTime<Utc>>`（`log.rs:26`）。原为 `SystemTime`；实测 chrono 0.4.45 `datetime/mod.rs:1931` 的 `From<SystemTime>` 内部是 `timestamp_opt(..).unwrap()` ⇒ 换掉后少两次转换、少一个 panic 点 |
| `Logger::Drop` | `log.rs:142`，`start_at.is_some()` 时打「未正常结束，启动于 …」⇒ 失败轮退出 `run()` 时**当轮**打印（§3.5 定稿） |

---

## 3. 设计定稿（已落地）：`Agent<'a, C>`

### 3.1 为什么是「抽象一层」而不是「给 `run_agent` 加参数」

`run_agent` 里**每 run 重建**的四样东西，本来就不是 run 级状态：

```rust
let mut messages = vec![system_prompt, user_task];   // 会话级
let tools = ToolKind::tools();                       // 会话级（恒定）
let tool_exec = Executor::new(sandbox_root)?;        // 会话级 ← 里面还带 clear_tmp
let mut logger = Logger::get_logger(sink)?;          // 会话级？→ §3.5 已定：留在 run 内
```

判据：**跨 run 必须活着的进字段，每 run 重算的留局部变量**。按此只有 `RunReport` 应留在 `run()` 内。

### 3.2 形状

```rust
pub struct Agent<'a, C: LlmClient> {
    client: &'a mut C,          // 四字段全私有
    messages: Vec<Message>,     // [0] = System，`reset()` 只保留它
    tools: Vec<WireTool>,
    tool_exec: Executor,        // clear_tmp 在 new() 里 = 只跑一次
}

impl<'a, C: LlmClient> Agent<'a, C> {
    pub fn new(client: &'a mut C, root: &Path) -> anyhow::Result<Self>
    pub async fn run(&mut self, task: &str, max_steps: usize, sink: &LogSink<'_>)
        -> anyhow::Result<RunReport>        // push User + mark + 调 run_inner + 失败回滚
    async fn run_inner(&mut self, ...) -> anyhow::Result<RunReport>
    pub fn reset(&mut self)                 // messages.truncate(1)
}
```

`run_agent` 退化成一行 wrapper（8 条用例只改调用点，断言体没动）。

顺手消灭的三件事：① `clear_tmp` 的 bug 变成**不可能**（构造 = 一次，不是"挪到进程启动"）；② `messages` 天然多轮；③ `tools` 只构造一次。

**`&mut C` 而不持有 `C`** 是刻意的：测试里 `client.seen` 跑完仍能访问。

### 3.3 参考 pi / opencode 得出的结论

pi 分四层（**逐行实测**）：

| 层 | 职责 | 自有状态 |
| --- | --- | --- |
| `runAgentLoop(context, config, emit, signal, streamFn)` | 纯循环 | **无**（原地 `currentContext.messages.push`） |
| `Agent` | 会话状态机 | `_state.{messages,isStreaming,streamingMessage,pendingToolCalls,errorMessage}` + `steeringQueue`/`followUpQueue` + `activeRun` |
| `AgentSession` | 宿主关注点 | extension / compaction / retry / steering / settings |
| `SessionManager` | transcript 持久化 | `fileEntries` / `byId` / `leafId` / branch |

opencode 分三层（**deepwiki 口径，二手**）：`Session`（API + inbox 投递，投递与执行分离）→ `SessionRunnerLLM.drain` / `runStep` → `SessionStep.attempt`（一次 `llm.stream`）；历史**不在 runner 内存**，存 DB 每步重载。

**结论：层数 = 功能数。** 他们多出来的层，正是我们「触发条件式不做」的那些功能（extension、compaction、durable store、steering）。我们需要的正好是两家**中间那层**，且合并成一个 struct。

### 3.4 四条直接照抄 / 补齐的决定

1. **循环保持函数，状态才进 struct**。`finished` / `run_report` / `step` 这些 run-local 变量不许进字段，否则 struct 会成杂物间。
2. **System message 是 `messages[0]` 的一部分，重置时只保留它**。实测 pi `reset()`：`let baseline = getCurrentSystemMessage(this._state.messages)` ⇒ 此前的「隐式空则塞 System」与「单独 `initial_messages()`」两个候选都不选。
3. **`continue()` 是独立入口**，不是「问模型你完成了吗」。实测 pi 的 `continue()` 要求最后一条是 assistant，否则抛错。我们的「外部判据决定再跑一轮」将来照此形状做。
4. **历史形状不变量**：`run()` 成功与失败必须留下**同一种形状**的历史。`run()` 记 `let mark = self.messages.len()`，`run_inner` 返回 `Err` 时 `self.messages.truncate(mark)`（`agent.rs:43-47`）。理由不是洁癖：失败若发生在上下文溢出 400 之后，坏历史会留在 `messages` 里 ⇒ 之后**每一轮都 400**，会话废掉；而且 `/retry` 会把同一任务叠到半坏历史上。单次 run 时进程一退就没了，**这个不变量只有 REPL 能触达**。

### 3.5 定稿：`Logger` 归属

`log.rs:42` 用 `.append(true)` ⇒ 文件可跨 run 累加；`start_at` / `start_wall` 是 **per-Logger** 字段，`end_timer()` 在 `TaskResult` 时清空。

**定为「留在 `run()` 内」**：实测 `agent.rs:37` 每次 run 新建 Logger ⇒
- 成功轮：`TaskResult` → `end_timer()` → `Drop` 静默
- 失败轮：退出 `run()` 时 `Drop` **当轮**打「未正常结束，启动于 <本轮起点>」，时机与文件都对
- 时间戳每轮从 `[+0.000s]` 重来，靠 `task()` 的分节头区分轮次

此前记的「Drop 会把提示拖到会话结束」只在**把 Logger 提到会话级**时才成立 ⇒ 不做。日志出现第二个消费者（TUI）时再谈。

### 3.6 现在不为流式 / TUI 预先设计数据结构

结论：**只定接缝位置，不定数据结构形态**。把改动分成两类：

**便宜（到那时再加）**

| 项 | 为什么便宜 |
| --- | --- |
| `enum Event` / delta 类型 | 新增类型 + 在**一个**调用点（`Logger::record`）展开 |
| delta 组装（tool_calls 分片、usage 收尾） | **run-local**，活在 `run()` 内部 |
| `is_streaming` / 半截消息缓冲 | 同上（除非 UI 要中途读） |
| `Arc<Mutex<State>>` | 只有「UI 中途读任意状态」才需要 |
| 取消（abort） | 阶段 3，`select!` + `AbortHandle`，与字段无关 |

**昂贵（现在必须定对）**

1. run-local 变量不许进 `Agent`（§3.4 第 1 条）。
2. **输出的唯一收敛点**：循环里只许 `logger.record(...)`，不许 `println!`。事件化时改这一个函数 + 6 个 `LogKind` 分支，全部输出自动跟着走。
3. **`LogSink` 不许长成「UI 的变体」**。`LogSink::Tui(handle)` 会把 `log.rs` 焊到 ratatui 上。pi 的做法是**回调**（`runAgentLoop(..., emit, ...)`），日志层只说「往哪儿写」。

**`Agent` 四字段在两个未来场景下都成立**：流式改的是 `LlmClient`（加 `stream()`）与循环体（边收边组装边 emit）；TUI 逼改的是输出形态 + 取消，不是状态结构。实测 pi 的 `Agent._state` 里我们没有的字段（`isStreaming` / `streamingMessage` / `steeringQueue`）**都是可加字段，不是结构改动**——不抄的前提是「我们没有采用 UI 从 agent 对象渲染」。

**到时的判据（只留一条）**：

> TUI 只消费事件 ⇒ 保留 `&mut self` 的单任务形态。
> TUI 需要中途读任意状态 ⇒ 才把 `Agent` 拆成 `state` + `runner` 并引入共享所有权。

### 3.7 字段清单与明确不做的

```rust
client / messages / tools / tool_exec        // 只这四个
```

| pi 的字段 | 为什么不抄 |
| --- | --- |
| `isStreaming` / `streamingMessage` | 阶段 3 流式 |
| `steeringQueue` / `followUpQueue` | 中途插话，阶段 3+ |
| `activeRun` | 我们的 `&mut self` 在编译期就禁了并发（pi 只能在运行期 `throw`） |
| `errorMessage` | 我们返回 `Result`，状态里不留错误 |
| `pendingToolCalls` | 我们同步逐个执行，没有「挂起中的调用」 |

---

## 4. 待办（带触发条件）

| # | 内容 | 触发条件 | 状态 |
| --- | --- | --- | --- |
| 1 | **REPL 回路**（`/` 分流 · 大小写 · 未知命令不执行 · 空行提示 · `/retry` `/reset` `/q`） | — | ✅ |
| 2 | `Agent<'a, C>` + `clear_tmp` 进 `new()` | — | ✅ |
| 3 | 分支 D 两条 `bail` 用例（`choices` 空 / 非 assistant） | 无（便宜，真零覆盖） | ⬜ |
| 4 | `RunReport.final_answer: Option<String>` | 出现第一个「不打印全流程、只要最终答案」的消费者（`src/bin/eval.rs` / 管道） | ⬜ 不做 |
| 5 | `length` 的两种成因（输出上限 vs 上下文溢出） | 先能发出 `max_tokens`，否则判据不成立 | ⬜ 不做 |
| 6 | 自动压缩重试 | 阶段 2 的 turn 分组 + 边界选择落地后 | ⬜ 不做 |
| 7 | 「外部判据决定继续」 | 出现「模型自称完成但机械判据没过」的实际案例 | ⬜ 不做 |
| 8 | `Logger` 归属与时间戳语义 | 日志出现第二个消费者（TUI） | ✅ 定稿：留在 `run()` 内（§3.5） |
| 9 | `Logger::Drop`（`log.rs:142`）的「未正常结束」在 REPL 下会失真：失败轮的 `start_at` 被下一轮 `task()` → `start_timer()`（`log.rs:66`）无条件覆盖 ⇒ 不是「晚响」而是：① 后续轮次成功时**根本不响** ② 只有「最后一轮失败」才响，且「启动于」已是最后一轮起点 ③ 失败轮在日志文件里没有任何 error 记录（错误只走 stderr）。**单次 run 下语义正确，不是 bug** | — | ✅ 定：Logger 留在 `run()` 内 ⇒ **该失真不发生**（§3.5） |
| 10 | **阶段 2 主判据修正**：真跑 `cached 72960 / prompt 76679 = 95%` ⇒ 裁剪收益主要是「防溢出」不是「省钱」；主判据用「是否逼近上限 / 是否 400」，token 降幅降为副判据 | 阶段 2 开始前 | ⬜ |
| 11 | 工具调用前的人工确认（approval）。**形状已定**：`run()` 收**参数化策略**（`&mut dyn FnMut(&ToolCall) -> Decision`，默认全允许），**绝不在 lib 里读 stdin** —— 否则 `examples/check_new.rs` / 将来 `eval` 的无人值守跑不了。与循环**不冲突**：确认发生在 `tool_calls` 分支、`tool_exec.run` **之前**，是可预期的同步点；冲突的是「中断」（`select!` + `AbortHandle`，阶段 3） | ① `Agent` 首次指向真实项目目录（非 `scratch/`）② 或加入破坏性工具（删除/重命名/git 写操作）。当前：单用户本地 + 沙箱 + `ALLOW_CMD` 白名单，不缺 | ⬜ 不做 |
| 12 | per-step usage 日志（`LogKind::Usage` 变体） | 阶段 2 第 0 步先试 `r.usage.iter().flatten().map(\|u\| u.prompt_tokens).max()`（峰值一行可得，不改库）；只有当需要「峰值出现在哪一步、那一步在干什么」时，才给 `log.rs` 加变体 | ⬜ 不做 |

---

## 5. 本阶段明确否决的做法

| 否决项 | 理由 |
| --- | --- |
| 「回传最后一条消息让 LLM 确认完成」 | 自我确认偏差，白烧一轮；pi/opencode 都不做。真实的对应物是 `continue()` 由**外部判据**触发 |
| 为假想的 provider 差异预建归一化层 | 差异吃在 impl 里，不吃在 trait 边界上（`plan_v1.md` §9） |
| `mockall` 之类 mock 库 | 需要的是 Fake + Spy（脚本 + `seen` 快照），30 行手写即可；mock 的期望式断言语义不匹配 |
| `tests/` 集成测试目录 | `tests/` 是独立 crate，看不见 `#[cfg(test)]` 的 `Scripted` ⇒ 假 client 要抄一份；而且它测的是循环内部，不是公开契约 |
| 抽公共的临时目录 helper | `tool.rs::FileHelper` 与 `agent.rs::tmp_root` 需求不同（造文件树 + Drop vs 只要目录存在），未达「同一份逻辑第二处」 |
| opencode 式「每步重载历史」 | 那是 durable store 的代价（可恢复 / 多客户端 / 崩溃续跑），我们没有那个需求 |

---

## 6. 验证命令（本阶段确认过的）

```bash
cargo test 2>&1 | tail -2                                    # 54 passed
cargo clippy --all-targets --message-format=short             # 0 warning（必须带 --all-targets）
cargo fmt --check                                             # clean
cargo test -- --list                                          # 用例清单：tool 43 / agent 8 / model 3
```

---

## 7. 版本记录

| 日期 | 变更 |
| --- | --- |
| 2026-12-04 | **阶段 1 结账**：`Agent<'a, C>` 落地 + REPL 回路（`main.rs` 79 行）；新增「历史形状不变量」（失败回滚），§3.5 `Logger` 归属定稿（留在 `run()` 内）；§1.6 多轮实测（5 轮，`cached` 0→11776）、§1.7 平台坑（Windows Ctrl-D 非 EOF、Ctrl-C `0xc000013a`、裸 `File` 不丢尾部、未知命令曾被执行）；判据：阶段 1 全部 ✅ |
| 2026-11-20 | `check_new` 移入 `examples/`（库不再有 `println!`）；日志改一会话一文件 `log::session_log_path()`；`Logger.start_wall` 由 `SystemTime` 换 `DateTime<Utc>`（少两次转换 + 去掉 `From<SystemTime>` 内部 `unwrap`）；§1.5 补入真跑验收实测（16 步 / 21 次 / 82430 tok / cached 95%）与阶段 2 主判据修正 |
| 2026-11-12 | §3.6 补入「不为流式 / TUI 预先设计数据结构」的判据与两类改动清单 |
| 2026-11-12 | 建立。阶段 1 结账（`Usage` / `RunReport` / 假 client 8 条 / 截断处理 / `messages.push` 修 bug），`Agent<'a, C>` 设计定稿 + pi／opencode 对照结论入档 |
