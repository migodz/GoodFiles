//! Fixed test data for performance measurements. The same arguments always give the same names.

use std::fs;
use std::io::Write;
use std::path::Path;

const WORDS: &str = "秋季 画册 项目 计划书 印刷 预算 版式 设计 封面 备选 拍摄 脚本 采访 录音 花絮 剪辑 图片 清单 素材 合同 报价 归档 样片 参考 资料 下载 会议 纪要 财务 报表 年度 总结 客户 需求 说明 测试 发布 重庆 银行 音乐 视频 课程 论文 初稿 终稿 修改 备份 照片 旅行 发票 简历 申请 材料 系统 架构 方案 数据 分析 市场 调研 产品 原型 用户 手册 培训 教程 长城 行业 重要 调整 朝阳 摘要 主页 资源 纸样 展映 report final draft budget invoice meeting notes design photo scan backup config index module readme setup release summary contract schedule";
const EXTENSIONS: [&str; 14] = [
    ".docx", ".pdf", ".xlsx", ".pptx", ".png", ".jpg", ".mp4", ".m4a", ".txt", ".md", ".psd",
    ".zip", ".json", "",
];

struct Names {
    state: u64,
    words: Vec<&'static str>,
}

impl Names {
    fn new() -> Self {
        Self {
            state: 0x9E37_79B9_7F4A_7C15,
            words: WORDS.split(' ').collect(),
        }
    }

    fn below(&mut self, limit: usize) -> usize {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 7;
        self.state ^= self.state << 17;
        (self.state % limit as u64) as usize
    }

    fn next(&mut self, number: usize) -> String {
        let mut name = String::new();
        for i in 0..2 + self.below(3) {
            let pick = self.below(self.words.len());
            let word = self.words[pick];
            if i > 0 && (word.is_ascii() || self.below(5) == 0) {
                name.push('_');
            }
            name.push_str(word);
        }
        name.push_str(&format!(" {number}"));
        name.push_str(EXTENSIONS[self.below(EXTENSIONS.len())]);
        name
    }
}

fn files(folder: &Path, count: usize) -> std::io::Result<()> {
    fs::create_dir_all(folder)?;
    let mut names = Names::new();
    for i in 0..count {
        fs::File::create(folder.join(names.next(i)))?;
    }
    Ok(())
}

fn name_list(path: &Path, count: usize) -> std::io::Result<()> {
    let mut out = std::io::BufWriter::new(fs::File::create(path)?);
    let mut names = Names::new();
    for i in 0..count {
        writeln!(out, "{}", names.next(i))?;
    }
    out.flush()
}

pub fn run(folder: &Path, sets: &[&str]) -> Result<(), String> {
    fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    let all = sets.is_empty();
    let wants = |name: &str| all || sets.contains(&name);
    let result = (|| {
        if wants("--files-1k") {
            files(&folder.join("files-1k"), 1_000)?;
        }
        if wants("--files-100k") {
            files(&folder.join("files-100k"), 100_000)?;
        }
        if wants("--names-1m") {
            name_list(&folder.join("names-1m.txt"), 1_000_000)?;
        }
        Ok::<(), std::io::Error>(())
    })();
    result.map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_unique_and_repeatable() {
        let make = || {
            let mut names = Names::new();
            (0..1000).map(|i| names.next(i)).collect::<Vec<_>>()
        };
        let first = make();
        assert_eq!(first, make());
        assert_eq!(
            first.iter().collect::<std::collections::HashSet<_>>().len(),
            1000
        );
    }
}
