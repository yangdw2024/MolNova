//! Atom — SOA 布局的原子数据

/// 全局原子 ID（连续编号 0..count-1）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AtomId(pub u32);

/// 元素类型索引（对应元素周期表原子序数 1-118）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ElementIndex(pub u8);

/// 原子位置（埃，f64 用于精确计算）
#[derive(Debug, Clone, Copy)]
pub struct PositionAngstrom(pub [f64; 3]);

/// SOA 布局的原子缓冲区
#[derive(Debug, Clone, Default)]
pub struct AtomBuffer {
    /// 坐标数组（每原子 3 个 f64）
    pub positions: Vec<f64>,
    /// 元素类型数组
    pub elements: Vec<ElementIndex>,
    /// 原子名（字典压缩的索引）
    pub name_indices: Vec<u32>,
    /// 残基索引
    pub residue_indices: Vec<i32>,
    /// 链索引
    pub chain_indices: Vec<i8>,
    /// 选中状态（bit-packed）
    pub selected: Vec<u64>,
    /// 隐藏状态（bit-packed）
    pub hidden: Vec<u64>,
}

impl AtomBuffer {
    /// 创建指定大小的空缓冲区
    pub fn new(capacity: usize) -> Self {
        Self {
            positions: Vec::with_capacity(capacity * 3),
            elements: Vec::with_capacity(capacity),
            name_indices: Vec::with_capacity(capacity),
            residue_indices: Vec::with_capacity(capacity),
            chain_indices: Vec::with_capacity(capacity),
            selected: Vec::new(),
            hidden: Vec::new(),
        }
    }

    /// 原子数量
    pub fn len(&self) -> usize {
        self.elements.len()
    }

    /// 是否为空
    pub fn is_empty(&self) -> bool {
        self.elements.is_empty()
    }
}
