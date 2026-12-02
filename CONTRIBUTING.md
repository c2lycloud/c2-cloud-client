# Contributing / 参与贡献

[中文](#中文) · [English](#english)

## 中文

欢迎提交 issue 和 pull request。

### 欢迎的改动

- 修 bug、改进兼容性（不同系统、不同版本的 VS Code 等）、翻译和文字修正、小功能。
- 大的改动（例如整体替换界面、改动客户端和服务器之间的协议）请先开 issue 讨论。
  协议跟着闭源的服务器一起变，外部 PR 一般不能单独改协议。

### 提交要求：DCO（Developer Certificate of Origin）

每个提交都要带 `Signed-off-by` 一行，表示你同意 [DCO 1.1](https://developercertificate.org/)：
这段代码是你写的，或者你有权按本项目的许可证（Apache-2.0）提交它。

```bash
git commit -s -m "说明"
```

会在提交信息末尾加上：

```
Signed-off-by: 你的名字 <你的邮箱>
```

没有 `Signed-off-by` 的提交不会被合并。提交的代码按 Apache-2.0 授权（见 `LICENSE` 第 5 条）。

### PR 怎么合并

这个仓库是我们内部仓库的公开副本。你的 PR 审核通过后，我们会把改动合进内部仓库（保留你的作者署名），
随下一次同步出现在这里，然后关闭 PR 并注明对应的提交。所以 PR 可能显示为「关闭」而不是「合并」，这是正常的。

正式版安装包由我们审核、签名后发布。

### 安全问题

请不要开公开 issue，写信到 **support@c2ly.com**。

### 名字和图标

见 [TRADEMARK.md](TRADEMARK.md)：基于本仓库发布你自己的版本时，请换掉「C2 Cloud」名字和图标。

## English

Issues and pull requests are welcome.

### What we welcome

- Bug fixes, compatibility improvements (other systems, other VS Code versions, …),
  translations and wording fixes, small features.
- For larger changes (replacing the interface as a whole, changing the protocol between
  client and server), please open an issue first. The protocol moves together with the
  closed-source server, so an outside PR generally cannot change it on its own.

### Requirement: DCO (Developer Certificate of Origin)

Every commit must carry a `Signed-off-by` line, stating that you agree to the
[DCO 1.1](https://developercertificate.org/): you wrote the code, or you have the right to
submit it under this project's license (Apache-2.0).

```bash
git commit -s -m "message"
```

adds this at the end of the commit message:

```
Signed-off-by: Your Name <your@email>
```

Commits without `Signed-off-by` will not be merged. Contributions are licensed under
Apache-2.0 (see section 5 of `LICENSE`).

### How PRs are merged

This repository is the public copy of our internal one. Once your PR is reviewed, we
apply it to the internal repository (keeping you as the author); it shows up here with
the next sync, and we close the PR pointing at that commit. So a PR may show as "closed"
rather than "merged": that is expected.

Official installers are reviewed, signed and published by us.

### Security issues

Please do not open a public issue; write to **support@c2ly.com**.

### Name and icons

See [TRADEMARK.md](TRADEMARK.md): if you publish your own build based on this repository,
replace the "C2 Cloud" name and icons.
