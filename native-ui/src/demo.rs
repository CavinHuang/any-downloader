#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DemoTask {
    pub name: String,
    pub percent: u8,
    pub active: bool,
}

const PREFIXES: &[&str] = &[
    "极速下载",
    "离线归档",
    "高清片源",
    "官方镜像",
    "精选合集",
    "同步备份",
    "研发资料",
    "内部发布",
    "年度整理",
    "云盘转存",
    "开源打包",
    "无损资源",
];

const QUALIFIERS: &[&str] = &[
    "4K版",
    "典藏版",
    "最终版",
    "修订稿",
    "完整版",
    "精校版",
    "双语字幕",
    "无损母带",
    "v2.4",
    "2026春季",
];

const CATEGORIES: &[(&[&str], &[&str])] = &[
    (
        &[
            "山海经纪录片",
            "城市航拍素材",
            "自然风光延时摄影",
            "独立电影展映",
            "太空望远镜影像",
        ],
        &["mp4", "mkv", "mov"],
    ),
    (
        &[
            "交响乐音乐会现场",
            "播客深度访谈",
            "雨声白噪音合集",
            "古典钢琴独奏集",
        ],
        &["flac", "mp3", "wav"],
    ),
    (
        &[
            "架构设计白皮书",
            "Rust系统编程手册",
            "古籍数字化扫描",
            "年度财务汇总报告",
            "前端组件设计规范",
        ],
        &["pdf", "epub", "docx"],
    ),
    (
        &[
            "跨平台离线安装包",
            "Linux发行版镜像",
            "机器学习训练数据集",
            "产品交互原型素材库",
            "开源工具链归档包",
            "云端项目完整备份",
        ],
        &["zip", "tar.gz", "7z", "iso", "dmg", "parquet"],
    ),
];

struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn next_index(&mut self, len: usize) -> usize {
        debug_assert!(len > 0);
        (self.next_u64() % (len as u64)) as usize
    }
}

fn generate_name(rng: &mut SplitMix64, seq: usize) -> String {
    let prefix = PREFIXES[rng.next_index(PREFIXES.len())];
    let (subjects, extensions) = CATEGORIES[rng.next_index(CATEGORIES.len())];
    let subject = subjects[rng.next_index(subjects.len())];
    let qualifier = QUALIFIERS[rng.next_index(QUALIFIERS.len())];
    let ext = extensions[rng.next_index(extensions.len())];
    format!("{prefix}_{subject}_{qualifier}_{seq:05}.{ext}")
}

pub fn fixtures(count: usize, active: usize, seed: u64) -> Vec<DemoTask> {
    let active_count = active.min(count);
    let mut rng = SplitMix64::new(seed);
    let mut tasks = Vec::with_capacity(count);

    for index in 0..count {
        let name = generate_name(&mut rng, index + 1);
        let progress = (rng.next_u64() % 100) as u8;
        let is_active = index < active_count;
        let percent = if is_active { progress } else { 100 };

        tasks.push(DemoTask {
            name,
            percent,
            active: is_active,
        });
    }

    tasks
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn assert_required_traits<T: std::fmt::Debug + Clone + PartialEq + Eq>() {}

    #[test]
    fn demo_task_derives_required_traits() {
        assert_required_traits::<DemoTask>();
        let task = DemoTask {
            name: "测试文件_00001.zip".to_string(),
            percent: 42,
            active: true,
        };
        assert_eq!(task.clone(), task);
    }

    #[test]
    fn fixtures_zero_count() {
        assert!(fixtures(0, 0, 42).is_empty());
        assert!(fixtures(0, 10, 42).is_empty());
        assert!(fixtures(0, usize::MAX, u64::MAX).is_empty());
    }

    #[test]
    fn fixtures_hundred_count() {
        let tasks = fixtures(100, 35, 12345);
        assert_eq!(tasks.len(), 100);

        for task in &tasks[..35] {
            assert!(task.active);
            assert!(task.percent < 100);
            assert!(task.name.chars().any(|c| !c.is_ascii()));
        }

        for task in &tasks[35..] {
            assert!(!task.active);
            assert_eq!(task.percent, 100);
            assert!(task.name.chars().any(|c| !c.is_ascii()));
        }

        let unique_names: HashSet<&str> = tasks.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(unique_names.len(), 100);

        let distinct_exts: HashSet<&str> = tasks
            .iter()
            .filter_map(|t| t.name.rsplit('.').next())
            .collect();
        assert!(distinct_exts.len() > 3);

        let distinct_percents: HashSet<u8> = tasks[..35].iter().map(|t| t.percent).collect();
        assert!(distinct_percents.len() > 5);
    }

    #[test]
    fn fixtures_ten_thousand_count() {
        let tasks = fixtures(10_000, 2_500, 2026);
        assert_eq!(tasks.len(), 10_000);

        assert!(tasks[..2_500].iter().all(|t| t.active && t.percent < 100));
        assert!(tasks[2_500..].iter().all(|t| !t.active && t.percent == 100));

        let unique_names: HashSet<&str> = tasks.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(unique_names.len(), 10_000);
    }

    #[test]
    fn fixtures_out_of_bounds_active() {
        let all_active = fixtures(100, 250, 7);
        assert_eq!(all_active.len(), 100);
        assert!(all_active.iter().all(|t| t.active && t.percent < 100));

        let max_active = fixtures(20, usize::MAX, 7);
        assert_eq!(max_active.len(), 20);
        assert!(max_active.iter().all(|t| t.active && t.percent < 100));

        let none_active = fixtures(20, 0, 7);
        assert_eq!(none_active.len(), 20);
        assert!(none_active.iter().all(|t| !t.active && t.percent == 100));
    }

    #[test]
    fn fixtures_deterministic_and_seed_overflow_safe() {
        for &seed in &[0u64, 1, u64::MAX - 1, u64::MAX] {
            let first = fixtures(32, 16, seed);
            let second = fixtures(32, 16, seed);
            assert_eq!(first, second);
            assert!(first[..16].iter().all(|t| t.active && t.percent < 100));
            assert!(first[16..].iter().all(|t| !t.active && t.percent == 100));
        }

        assert_ne!(fixtures(32, 16, u64::MAX), fixtures(32, 16, 0));
        assert_ne!(fixtures(32, 16, u64::MAX), fixtures(32, 16, u64::MAX - 1));
    }
}
