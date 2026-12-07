//! In-Memory Compressed Sparse Row (CSR) Graph Cache for HippoRAG.
//!
//! Architectural Solution for L3 Knowledge Graph multi-hop retrieval under 10ms.
//! Maintains compact, cache-friendly flat arrays (`row_ptr`, `col_indices`, `weights`)
//! and executes 3-iteration Personalized PageRank (PPR) via Sparse Matrix-Vector (SpMV)
//! multiplication on CPU with zero disk I/O.

use rusqlite::Connection;
use std::collections::HashMap;
use std::sync::atomic::{AtomicI32, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, RwLock};

/// Phạm vi chủ sở hữu mặc định cho cạnh L3 nội bộ / dữ liệu trước K51.
pub const DEFAULT_L3_OWNER_DOMAIN: &str = "memory_owner:local";
/// Nhãn hội thoại mặc định cho cạnh L3 thêm trực tiếp (không qua consolidation).
pub const DEFAULT_L3_CATEGORY: &str = "conversation:default";

static L3_DB_GENERATIONS: OnceLock<RwLock<HashMap<String, Arc<AtomicU64>>>> = OnceLock::new();
static NEXT_IN_MEMORY_APP_ID: AtomicI32 = AtomicI32::new(1);

fn l3_db_generations() -> &'static RwLock<HashMap<String, Arc<AtomicU64>>> {
    L3_DB_GENERATIONS.get_or_init(|| RwLock::new(HashMap::new()))
}

fn db_identity_key(conn: &Connection) -> Option<String> {
    if let Some(path) = conn.path() {
        if !path.is_empty() {
            let normalized = std::fs::canonicalize(path)
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|_| path.to_string());
            return Some(format!("file:{normalized}"));
        }
    }
    let app_id: i32 = conn
        .query_row("PRAGMA application_id", [], |row| row.get(0))
        .unwrap_or(0);
    if app_id != 0 {
        Some(format!("mem:{app_id}"))
    } else {
        None
    }
}

/// Lấy (hoặc khởi tạo) bộ đếm thế hệ L3 gắn riêng cho đúng DB của `conn`.
///
/// Cô lập theo từng DB (đường dẫn file chuẩn hoá hoặc `PRAGMA application_id`
/// cho `DatabasePool::new_in_memory`) để thao tác xoá trên DB này tuyệt đối
/// không ép `DatabasePool` của DB khác dựng lại `CsrGraph` song song.
pub fn l3_generation_counter_for_conn(conn: &Connection, ensure_mem_id: bool) -> Arc<AtomicU64> {
    let key = match db_identity_key(conn) {
        Some(k) => k,
        None if ensure_mem_id => {
            let app_id = NEXT_IN_MEMORY_APP_ID.fetch_add(1, Ordering::Relaxed);
            let _ = conn.execute_batch(&format!("PRAGMA application_id = {app_id};"));
            format!("mem:{app_id}")
        }
        None => return Arc::new(AtomicU64::new(0)),
    };
    if let Ok(guard) = l3_db_generations().read() {
        if let Some(counter) = guard.get(&key) {
            return Arc::clone(counter);
        }
    }
    let mut guard = l3_db_generations()
        .write()
        .unwrap_or_else(|e| e.into_inner());
    Arc::clone(
        guard
            .entry(key)
            .or_insert_with(|| Arc::new(AtomicU64::new(0))),
    )
}

/// Đánh dấu đồ thị L3 trên đúng DB của `conn` đã bị xoá/sửa ngoài `DbActor`,
/// chỉ buộc các `DatabasePool` mở cùng DB đó dựng lại ảnh chụp `CsrGraph`
/// trước lần đọc tiếp theo.
pub fn mark_l3_graph_mutated(conn: &Connection) -> u64 {
    let Some(key) = db_identity_key(conn) else {
        return 0;
    };
    if let Ok(guard) = l3_db_generations().read() {
        if let Some(counter) = guard.get(&key) {
            return counter.fetch_add(1, Ordering::AcqRel) + 1;
        }
    }
    let mut guard = l3_db_generations()
        .write()
        .unwrap_or_else(|e| e.into_inner());
    let counter = guard
        .entry(key)
        .or_insert_with(|| Arc::new(AtomicU64::new(0)));
    counter.fetch_add(1, Ordering::AcqRel) + 1
}

/// Chuẩn hoá chuỗi để so khớp tên thực thể: NFC rồi chữ thường. Chuỗi tiếng Việt gõ
/// dạng tổ hợp (NFD, "a" + dấu) và dạng dựng sẵn (NFC) trông giống nhau nhưng
/// `contains` byte-wise sẽ không khớp.
fn fold_for_match(s: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    s.nfc().collect::<String>().to_lowercase()
}

/// An edge representation during dynamic graph editing.
#[derive(Debug, Clone)]
pub struct DynamicEdge {
    pub target: usize,
    pub relation: String,
    pub weight: f32,
    /// `true` nếu đây là cạnh ngược tự thêm cho đồ thị hai chiều (không phải chiều gốc).
    pub reverse: bool,
    /// Phạm vi chủ sở hữu (`memory_owner:<owner_id>`).
    pub owner_domain: String,
    /// Phạm vi hội thoại / nguồn (`conversation:<conversation_id>`).
    pub category: String,
}

/// Compressed Sparse Row (CSR) Graph Cache in RAM.
#[derive(Debug, Clone)]
pub struct CsrGraph {
    /// Mapping from string node ID to continuous integer index.
    node_to_idx: HashMap<String, usize>,
    /// Mapping from continuous index to string node ID.
    idx_to_node: Vec<String>,
    /// Human-readable entity labels.
    node_labels: Vec<String>,
    /// Entity properties JSON string.
    node_properties: Vec<String>,
    /// Precomputed lowercase node IDs for zero-allocation seed searching.
    node_ids_lower: Vec<String>,
    /// Precomputed lowercase entity labels for zero-allocation seed searching.
    node_labels_lower: Vec<String>,

    /// Dynamic adjacency list for low-overhead modifications: node_idx -> list of outgoing edges.
    adjacency: Vec<Vec<DynamicEdge>>,

    /// CSR Row Pointers: length N + 1. `row_ptr[i]` to `row_ptr[i+1]` defines outgoing edges for node `i`.
    row_ptr: Vec<usize>,
    /// CSR Column Indices: length M (total edges). Destination node indices.
    col_indices: Vec<usize>,
    /// CSR Row-Normalized Transition Probabilities: length M. Sum for each non-empty row is 1.0.
    weights: Vec<f32>,
    /// CSR Relations for path explanation: length M.
    edge_relations: Vec<String>,
    /// Cờ cạnh ngược song song với `edge_relations`: length M.
    edge_reverse: Vec<bool>,
    /// Phạm vi chủ sở hữu song song với `edge_relations`: length M.
    edge_owner_domains: Vec<String>,
    /// Phạm vi hội thoại song song với `edge_relations`: length M.
    edge_categories: Vec<String>,

    /// Flag indicating whether CSR flat arrays need recompilation after graph mutations.
    dirty: bool,
}

impl Default for CsrGraph {
    fn default() -> Self {
        Self::new()
    }
}

impl CsrGraph {
    /// Creates an empty CSR graph cache.
    pub fn new() -> Self {
        Self {
            node_to_idx: HashMap::new(),
            idx_to_node: Vec::new(),
            node_labels: Vec::new(),
            node_properties: Vec::new(),
            node_ids_lower: Vec::new(),
            node_labels_lower: Vec::new(),
            adjacency: Vec::new(),
            row_ptr: vec![0],
            col_indices: Vec::new(),
            weights: Vec::new(),
            edge_relations: Vec::new(),
            edge_reverse: Vec::new(),
            edge_owner_domains: Vec::new(),
            edge_categories: Vec::new(),
            dirty: false,
        }
    }

    /// Returns true if the graph has been mutated and requires CSR compilation.
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Number of nodes in the graph.
    pub fn node_count(&self) -> usize {
        self.idx_to_node.len()
    }

    /// Number of directed edges in the graph.
    pub fn edge_count(&self) -> usize {
        if self.dirty {
            self.adjacency.iter().map(|edges| edges.len()).sum()
        } else {
            self.col_indices.len()
        }
    }

    /// Returns the node index if it exists.
    pub fn get_node_index(&self, id: &str) -> Option<usize> {
        self.node_to_idx.get(id).copied()
    }

    /// Returns the node ID for a given index.
    pub fn get_node_id(&self, idx: usize) -> Option<&str> {
        self.idx_to_node.get(idx).map(|s| s.as_str())
    }

    /// Returns the node label for a given index.
    pub fn get_node_label(&self, idx: usize) -> Option<&str> {
        self.node_labels.get(idx).map(|s| s.as_str())
    }

    /// Returns the node properties JSON for a given index.
    pub fn get_node_properties(&self, idx: usize) -> Option<&str> {
        self.node_properties.get(idx).map(|s| s.as_str())
    }

    /// Adds or updates a node in the graph cache.
    pub fn add_node(&mut self, id: String, label: String, properties: String) -> usize {
        let label_lower = fold_for_match(&label);
        if let Some(&idx) = self.node_to_idx.get(&id) {
            self.node_labels[idx] = label;
            if idx < self.node_labels_lower.len() {
                self.node_labels_lower[idx] = label_lower;
            }
            self.node_properties[idx] = properties;
            idx
        } else {
            let idx = self.idx_to_node.len();
            let id_lower = fold_for_match(&id);
            self.node_to_idx.insert(id.clone(), idx);
            self.idx_to_node.push(id);
            self.node_labels.push(label);
            self.node_ids_lower.push(id_lower);
            self.node_labels_lower.push(label_lower);
            self.node_properties.push(properties);
            self.adjacency.push(Vec::new());
            self.dirty = true;
            idx
        }
    }

    /// Adds a directed edge from `source` to `target` with default local scope.
    /// If `bidirectional` is true, an edge in the opposite direction is also added.
    pub fn add_edge(
        &mut self,
        source: &str,
        target: &str,
        relation: &str,
        weight: f32,
        bidirectional: bool,
    ) {
        self.add_scoped_edge(
            source,
            target,
            relation,
            weight,
            bidirectional,
            DEFAULT_L3_OWNER_DOMAIN,
            DEFAULT_L3_CATEGORY,
        );
    }

    /// Adds a directed edge tagged with explicit `owner_domain` and `category` scope (K51).
    #[allow(clippy::too_many_arguments)]
    pub fn add_scoped_edge(
        &mut self,
        source: &str,
        target: &str,
        relation: &str,
        weight: f32,
        bidirectional: bool,
        owner_domain: &str,
        category: &str,
    ) {
        let u = match self.node_to_idx.get(source) {
            Some(&idx) => idx,
            None => self.add_node(source.to_string(), source.to_string(), "{}".to_string()),
        };
        let v = match self.node_to_idx.get(target) {
            Some(&idx) => idx,
            None => self.add_node(target.to_string(), target.to_string(), "{}".to_string()),
        };

        // Add u -> v
        self.add_or_update_adjacency(u, v, relation, weight, false, owner_domain, category);

        // Add v -> u if bidirectional
        if bidirectional {
            self.add_or_update_adjacency(v, u, relation, weight, true, owner_domain, category);
        }

        self.dirty = true;
    }

    #[allow(clippy::too_many_arguments)]
    fn add_or_update_adjacency(
        &mut self,
        u: usize,
        v: usize,
        relation: &str,
        weight: f32,
        reverse: bool,
        owner_domain: &str,
        category: &str,
    ) {
        if let Some(existing) = self.adjacency[u].iter_mut().find(|e| {
            e.target == v
                && e.relation == relation
                && e.owner_domain == owner_domain
                && e.category == category
        }) {
            existing.weight = weight;
            // Một cạnh gốc cùng chiều luôn thắng cạnh ngược tự thêm.
            existing.reverse = existing.reverse && reverse;
        } else {
            self.adjacency[u].push(DynamicEdge {
                target: v,
                relation: relation.to_string(),
                weight,
                reverse,
                owner_domain: owner_domain.to_string(),
                category: category.to_string(),
            });
        }
    }

    /// Recompiles dynamic adjacency list into flat CSR representation.
    /// Normalizes row weights so each row sums to 1.0 (row-stochastic transition probability).
    pub fn compile_csr(&mut self) {
        let n = self.idx_to_node.len();
        let total_edges: usize = self.adjacency.iter().map(|edges| edges.len()).sum();

        let mut row_ptr = Vec::with_capacity(n + 1);
        let mut col_indices = Vec::with_capacity(total_edges);
        let mut weights = Vec::with_capacity(total_edges);
        let mut edge_relations = Vec::with_capacity(total_edges);
        let mut edge_reverse = Vec::with_capacity(total_edges);
        let mut edge_owner_domains = Vec::with_capacity(total_edges);
        let mut edge_categories = Vec::with_capacity(total_edges);

        let mut current_offset = 0;
        row_ptr.push(0);

        // `[..n]` panics exactly where `self.adjacency[u]` for u in 0..n did,
        // if adjacency were ever shorter than idx_to_node.
        for edges in &self.adjacency[..n] {
            let count = edges.len();

            if count == 0 {
                row_ptr.push(current_offset);
                continue;
            }

            // Calculate total raw weight for row normalization
            let raw_sum: f32 = edges.iter().map(|e| e.weight.max(0.0)).sum();

            for edge in edges {
                col_indices.push(edge.target);
                edge_relations.push(edge.relation.clone());
                edge_reverse.push(edge.reverse);
                edge_owner_domains.push(edge.owner_domain.clone());
                edge_categories.push(edge.category.clone());

                let norm_weight = if raw_sum > 0.0 {
                    edge.weight.max(0.0) / raw_sum
                } else {
                    1.0 / count as f32
                };
                weights.push(norm_weight);
            }

            current_offset += count;
            row_ptr.push(current_offset);
        }

        self.row_ptr = row_ptr;
        self.col_indices = col_indices;
        self.weights = weights;
        self.edge_relations = edge_relations;
        self.edge_reverse = edge_reverse;
        self.edge_owner_domains = edge_owner_domains;
        self.edge_categories = edge_categories;
        if self.node_ids_lower.len() != self.idx_to_node.len() {
            self.node_ids_lower = self.idx_to_node.iter().map(|s| fold_for_match(s)).collect();
        }
        if self.node_labels_lower.len() != self.node_labels.len() {
            self.node_labels_lower = self.node_labels.iter().map(|s| fold_for_match(s)).collect();
        }
        self.dirty = false;
    }

    /// Creates a lightweight read-only snapshot for publishing to `ArcSwap`.
    /// The snapshot retains all flat CSR arrays and node indices, but omits
    /// the dynamic `adjacency` vector list, eliminating tens of thousands of
    /// heap allocations during snapshot cloning.
    pub fn to_read_snapshot(&self) -> Self {
        Self {
            node_to_idx: self.node_to_idx.clone(),
            idx_to_node: self.idx_to_node.clone(),
            node_labels: self.node_labels.clone(),
            node_properties: self.node_properties.clone(),
            node_ids_lower: self.node_ids_lower.clone(),
            node_labels_lower: self.node_labels_lower.clone(),
            adjacency: Vec::new(),
            row_ptr: self.row_ptr.clone(),
            col_indices: self.col_indices.clone(),
            weights: self.weights.clone(),
            edge_relations: self.edge_relations.clone(),
            edge_reverse: self.edge_reverse.clone(),
            edge_owner_domains: self.edge_owner_domains.clone(),
            edge_categories: self.edge_categories.clone(),
            dirty: false,
        }
    }

    /// Trả đồ thị con đã biên dịch chỉ chứa các cạnh (và hai nút đầu mút) khớp
    /// `owner_domain` và tuỳ chọn `required_category` (K51).
    ///
    /// Fail-closed: `owner_domain` rỗng luôn trả đồ thị rỗng; nút chỉ thuộc phạm
    /// vi khác không xuất hiện trong đồ thị con nên không thể khớp hạt giống hay
    /// lan truyền qua PPR.
    pub fn filter_by_scope(&self, owner_domain: &str, required_category: Option<&str>) -> Self {
        let owner_domain = owner_domain.trim();
        if owner_domain.is_empty() || self.idx_to_node.is_empty() {
            return Self::new();
        }

        let matches_scope = |dom: &str, cat: &str| -> bool {
            if dom != owner_domain {
                return false;
            }
            match required_category {
                Some(req_cat) => cat == req_cat,
                None => true,
            }
        };

        let mut scoped = Self::new();
        let ensure_node = |g: &mut Self, idx: usize| {
            let id = &self.idx_to_node[idx];
            if g.node_to_idx.contains_key(id) {
                return;
            }
            let label = self
                .node_labels
                .get(idx)
                .cloned()
                .unwrap_or_else(|| id.clone());
            let props = self
                .node_properties
                .get(idx)
                .cloned()
                .unwrap_or_else(|| "{}".to_string());
            g.add_node(id.clone(), label, props);
        };

        if !self.dirty {
            let n = self.idx_to_node.len();
            for u in 0..n {
                let start = self.row_ptr[u];
                let end = self.row_ptr[u + 1];
                for e in start..end {
                    if self.edge_reverse[e] {
                        continue;
                    }
                    let dom = self
                        .edge_owner_domains
                        .get(e)
                        .map(String::as_str)
                        .unwrap_or("");
                    let cat = self
                        .edge_categories
                        .get(e)
                        .map(String::as_str)
                        .unwrap_or("");
                    if !matches_scope(dom, cat) {
                        continue;
                    }
                    let v = self.col_indices[e];
                    ensure_node(&mut scoped, u);
                    ensure_node(&mut scoped, v);
                    scoped.add_scoped_edge(
                        &self.idx_to_node[u],
                        &self.idx_to_node[v],
                        &self.edge_relations[e],
                        self.weights[e],
                        true,
                        dom,
                        cat,
                    );
                }
            }
        } else {
            for (u, edges) in self.adjacency.iter().enumerate() {
                for edge in edges {
                    if edge.reverse || !matches_scope(&edge.owner_domain, &edge.category) {
                        continue;
                    }
                    ensure_node(&mut scoped, u);
                    ensure_node(&mut scoped, edge.target);
                    scoped.add_scoped_edge(
                        &self.idx_to_node[u],
                        &self.idx_to_node[edge.target],
                        &edge.relation,
                        edge.weight,
                        true,
                        &edge.owner_domain,
                        &edge.category,
                    );
                }
            }
        }

        scoped.compile_csr();
        scoped
    }

    /// Loads graph structure from SQLite `l3_nodes` and `l3_edges` tables.
    pub fn from_db(conn: &Connection) -> Result<Self, rusqlite::Error> {
        let mut graph = Self::new();

        // 1. Load nodes
        let mut node_stmt = conn.prepare("SELECT id, label, properties FROM l3_nodes")?;
        let node_rows = node_stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?;

        for row in node_rows {
            let (id, label, properties) = row?;
            graph.add_node(id, label, properties);
        }

        // 2. Load active edges (obsolete = 0, valid_to IS NULL) kèm nhãn phạm vi (K51)
        let mut edge_stmt = conn.prepare(
            "SELECT source, target, relation, weight, owner_domain, category
             FROM l3_edges
             WHERE obsolete = 0 AND valid_to IS NULL",
        )?;
        let edge_rows = edge_stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, f64>(3)? as f32,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
            ))
        })?;

        for row in edge_rows {
            let (source, target, relation, weight, owner_domain, category) = row?;
            // By default, treat knowledge relations bidirectionally for HippoRAG multi-hop spreading
            graph.add_scoped_edge(
                &source,
                &target,
                &relation,
                weight,
                true,
                &owner_domain,
                &category,
            );
        }

        // 3. Compile into contiguous flat CSR arrays
        graph.compile_csr();

        Ok(graph)
    }

    /// Executes HippoRAG Personalized PageRank (PPR) using 3 iterations of SpMV.
    ///
    /// Mathematical formulation:
    /// $$\mathbf{p}^{(k+1)} = (1 - d)\mathbf{s} + d \mathbf{M} \mathbf{p}^{(k)}$$
    ///
    /// - `seeds`: Initial preference nodes and their activation weights `[(&node_id, weight)]`.
    /// - `iterations`: Number of SpMV power iterations (default: 3).
    /// - `damping`: Damping factor $d$ (default: 0.85).
    /// - `top_k`: Number of top-ranked entities to return.
    ///
    /// Returns sorted pairs of `(node_id, score)` in descending order of activation.
    pub fn personalized_pagerank(
        &mut self,
        seeds: &[(&str, f32)],
        iterations: usize,
        damping: f32,
        top_k: usize,
    ) -> Vec<(String, f32)> {
        if self.dirty {
            self.compile_csr();
        }

        let n = self.idx_to_node.len();
        if n == 0 || seeds.is_empty() {
            return Vec::new();
        }

        // 1. Build and normalize seed preference vector s
        let mut s = vec![0.0f32; n];
        let mut seed_sum = 0.0f32;
        for &(seed_id, raw_weight) in seeds {
            if let Some(&idx) = self.node_to_idx.get(seed_id) {
                let w = raw_weight.max(0.0);
                s[idx] += w;
                seed_sum += w;
            }
        }

        if seed_sum <= 0.0 {
            return Vec::new();
        }

        for val in s.iter_mut() {
            *val /= seed_sum;
        }

        // 2. Power iteration: p^(0) = s
        let mut p = s.clone();
        let mut next_p = vec![0.0f32; n];
        let restart_factor = 1.0 - damping;

        for _ in 0..iterations {
            // Base restart distribution: (1 - d) * s
            for i in 0..n {
                next_p[i] = restart_factor * s[i];
            }

            // SpMV: for each source node u, distribute its probability mass p[u] across outgoing edges
            for (u, &p_u) in p.iter().enumerate().take(n) {
                if p_u <= 1e-7 {
                    continue;
                }

                let start = self.row_ptr[u];
                let end = self.row_ptr[u + 1];

                let factor = damping * p_u;
                for e in start..end {
                    let v = self.col_indices[e];
                    let w = self.weights[e];
                    next_p[v] += factor * w;
                }
            }

            std::mem::swap(&mut p, &mut next_p);
        }

        // 3. Rank entities by activation score
        let mut scored_indices: Vec<(usize, f32)> = p
            .into_iter()
            .enumerate()
            .filter(|(_, score)| *score > 1e-6)
            .collect();

        if scored_indices.len() > top_k {
            scored_indices.select_nth_unstable_by(top_k, |a, b| {
                b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal)
            });
            scored_indices.truncate(top_k);
        }

        scored_indices
            .sort_unstable_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));

        scored_indices
            .into_iter()
            .map(|(idx, score)| (self.idx_to_node[idx].clone(), score))
            .collect()
    }

    /// Read-only version of Personalized PageRank.
    ///
    /// If the CSR arrays are compiled (`!self.dirty`), executes via contiguous flat CSR SpMV.
    /// If the graph is dirty (`self.dirty`), gracefully falls back to dynamic adjacency traversal
    /// ensuring non-empty, accurate multi-hop retrieval without requiring an exclusive write lock.
    pub fn personalized_pagerank_readonly(
        &self,
        seeds: &[(&str, f32)],
        iterations: usize,
        damping: f32,
        top_k: usize,
    ) -> Vec<(String, f32)> {
        let n = self.idx_to_node.len();
        if n == 0 || seeds.is_empty() {
            return Vec::new();
        }

        // 1. Build and normalize seed preference vector s
        let mut s = vec![0.0f32; n];
        let mut seed_sum = 0.0f32;
        for &(seed_id, raw_weight) in seeds {
            if let Some(&idx) = self.node_to_idx.get(seed_id) {
                let w = raw_weight.max(0.0);
                s[idx] += w;
                seed_sum += w;
            }
        }

        if seed_sum <= 0.0 {
            return Vec::new();
        }

        for val in s.iter_mut() {
            *val /= seed_sum;
        }

        // 2. Power iteration: p^(0) = s
        let mut p = s.clone();
        let mut next_p = vec![0.0f32; n];
        let restart_factor = 1.0 - damping;

        for _ in 0..iterations {
            for i in 0..n {
                next_p[i] = restart_factor * s[i];
            }

            if !self.dirty {
                // High-performance contiguous flat CSR SpMV path
                for (u, &p_u) in p.iter().enumerate().take(n) {
                    if p_u <= 1e-7 {
                        continue;
                    }

                    let start = self.row_ptr[u];
                    let end = self.row_ptr[u + 1];

                    let factor = damping * p_u;
                    for e in start..end {
                        let v = self.col_indices[e];
                        let w = self.weights[e];
                        next_p[v] += factor * w;
                    }
                }
            } else {
                // Graceful fallback: dynamic adjacency list traversal when uncompiled/dirty
                for (u, &p_u) in p.iter().enumerate().take(n) {
                    if p_u <= 1e-7 {
                        continue;
                    }

                    let edges = &self.adjacency[u];
                    if edges.is_empty() {
                        continue;
                    }

                    let raw_sum: f32 = edges.iter().map(|e| e.weight.max(0.0)).sum();
                    let count = edges.len();
                    let factor = damping * p_u;

                    for edge in edges {
                        let norm_weight = if raw_sum > 0.0 {
                            edge.weight.max(0.0) / raw_sum
                        } else {
                            1.0 / count as f32
                        };
                        next_p[edge.target] += factor * norm_weight;
                    }
                }
            }

            std::mem::swap(&mut p, &mut next_p);
        }

        // 3. Rank entities by activation score
        let mut scored_indices: Vec<(usize, f32)> = p
            .into_iter()
            .enumerate()
            .filter(|(_, score)| *score > 1e-6)
            .collect();

        if scored_indices.len() > top_k {
            scored_indices.select_nth_unstable_by(top_k, |a, b| {
                b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal)
            });
            scored_indices.truncate(top_k);
        }

        scored_indices
            .sort_unstable_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));

        scored_indices
            .into_iter()
            .map(|(idx, score)| (self.idx_to_node[idx].clone(), score))
            .collect()
    }

    /// Liệt kê các cạnh gốc (đúng chiều đã lưu, không kèm cạnh ngược tự thêm) mà cả hai
    /// đầu đều nằm trong `node_ids`. Trả `(nhãn nguồn, quan hệ, nhãn đích)`, thứ tự theo
    /// thứ tự `node_ids` rồi thứ tự cạnh — ổn định giữa các lần gọi.
    pub fn edges_among(&self, node_ids: &[String]) -> Vec<(String, String, String)> {
        let members: Vec<usize> = node_ids
            .iter()
            .filter_map(|id| self.node_to_idx.get(id).copied())
            .collect();
        let member_set: std::collections::HashSet<usize> = members.iter().copied().collect();
        let mut out = Vec::new();
        for &u in &members {
            if !self.dirty {
                let (start, end) = (self.row_ptr[u], self.row_ptr[u + 1]);
                for e in start..end {
                    let v = self.col_indices[e];
                    if !self.edge_reverse[e] && member_set.contains(&v) {
                        out.push((
                            self.node_labels[u].clone(),
                            self.edge_relations[e].clone(),
                            self.node_labels[v].clone(),
                        ));
                    }
                }
            } else {
                for edge in &self.adjacency[u] {
                    if !edge.reverse && member_set.contains(&edge.target) {
                        out.push((
                            self.node_labels[u].clone(),
                            edge.relation.clone(),
                            self.node_labels[edge.target].clone(),
                        ));
                    }
                }
            }
        }
        out
    }

    /// Finds seed nodes in the graph that match words or phrases from the query text.
    pub fn find_seed_nodes(&self, query: &str, max_seeds: usize) -> Vec<(String, f32)> {
        let query_lower = fold_for_match(query);
        let mut matched = Vec::new();

        for (idx, id) in self.idx_to_node.iter().enumerate() {
            let id_lower = self
                .node_ids_lower
                .get(idx)
                .map(|s| s.as_str())
                .unwrap_or("");
            let label_lower = self
                .node_labels_lower
                .get(idx)
                .map(|s| s.as_str())
                .unwrap_or("");

            // Match if query contains node id or label (word boundary or substring for compound words)
            let matches_id = !id_lower.is_empty() && query_lower.contains(id_lower);
            let matches_label = !label_lower.is_empty() && query_lower.contains(label_lower);
            if matches_id || matches_label {
                // Heuristic score: length of match
                let label_len = self.node_labels.get(idx).map(|l| l.len()).unwrap_or(0);
                let weight = 1.0f32 + (label_len as f32 * 0.05);
                matched.push((id.clone(), weight));
            }
        }

        if matched.len() > max_seeds {
            matched.select_nth_unstable_by(max_seeds, |a, b| {
                b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal)
            });
            matched.truncate(max_seeds);
        }
        matched.sort_unstable_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));

        matched
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_csr_compilation_and_row_stochastic_normalization() {
        let mut graph = CsrGraph::new();
        graph.add_node("A".into(), "Node A".into(), "{}".into());
        graph.add_node("B".into(), "Node B".into(), "{}".into());
        graph.add_node("C".into(), "Node C".into(), "{}".into());

        // A -> B (weight 1.0), A -> C (weight 3.0)
        graph.add_edge("A", "B", "connects", 1.0, false);
        graph.add_edge("A", "C", "connects", 3.0, false);

        graph.compile_csr();

        assert_eq!(graph.node_count(), 3);
        assert_eq!(graph.edge_count(), 2);

        // Row 0 (A) should have 2 edges, normalized to 1/4 (0.25) and 3/4 (0.75)
        let a_idx = graph.get_node_index("A").unwrap();
        let start = graph.row_ptr[a_idx];
        let end = graph.row_ptr[a_idx + 1];
        assert_eq!(end - start, 2);

        let w1 = graph.weights[start];
        let w2 = graph.weights[start + 1];
        assert!((w1 + w2 - 1.0).abs() < 1e-5);
        assert!((w1 - 0.25).abs() < 1e-5);
        assert!((w2 - 0.75).abs() < 1e-5);
    }

    #[test]
    fn test_hipporag_multi_hop_activation() {
        let mut graph = CsrGraph::new();
        // Construct chain: A -> B -> C and isolated node D
        graph.add_edge("A", "B", "leads_to", 1.0, true);
        graph.add_edge("B", "C", "leads_to", 1.0, true);
        graph.add_node("D".into(), "Node D".into(), "{}".into());
        graph.compile_csr();

        // Activate seed A
        let seeds = [("A", 1.0f32)];
        let ppr = graph.personalized_pagerank(&seeds, 3, 0.85, 4);

        assert!(!ppr.is_empty());
        let node_scores: HashMap<String, f32> = ppr.into_iter().collect();
        // A, B, C must be activated
        assert!(node_scores.contains_key("A"));
        assert!(node_scores.contains_key("B"));
        assert!(node_scores.contains_key("C"));

        // Multi-hop C (2 hops away from A) must have non-zero score
        assert!(node_scores["C"] > 0.0);
        assert!(node_scores["B"] > 0.0);
        assert!(node_scores["A"] > 0.0);

        // Isolated node D must not be activated
        assert!(!node_scores.contains_key("D"));
    }

    #[test]
    fn test_find_seed_nodes() {
        let mut graph = CsrGraph::new();
        graph.add_node("paris".into(), "Paris".into(), "{}".into());
        graph.add_node("tokyo".into(), "Tokyo".into(), "{}".into());
        graph.add_node("eiffel".into(), "Eiffel Tower".into(), "{}".into());

        let seeds = graph.find_seed_nodes("Tôi muốn đi du lịch Paris ngắm Eiffel Tower", 5);
        assert_eq!(seeds.len(), 2);
        let ids: Vec<String> = seeds.into_iter().map(|(id, _)| id).collect();
        assert!(ids.contains(&"paris".to_string()));
        assert!(ids.contains(&"eiffel".to_string()));
    }

    #[test]
    fn test_csr_graph_dirty_fallback_and_compilation() {
        let mut graph = CsrGraph::new();
        assert!(!graph.is_dirty());

        graph.add_edge("Alice", "Bob", "collaborates_with", 1.0, true);
        graph.add_edge("Bob", "Charlie", "manages", 1.0, true);

        // Graph is dirty because compile_csr was not called
        assert!(graph.is_dirty());
        assert_eq!(graph.edge_count(), 4); // Bidirectional

        // Read-only PPR must execute via adjacency fallback and succeed
        let seeds = [("Alice", 1.0f32)];
        let ppr_dirty = graph.personalized_pagerank_readonly(&seeds, 3, 0.85, 3);
        assert!(
            !ppr_dirty.is_empty(),
            "Dirty fallback must return active nodes"
        );
        let dirty_map: std::collections::HashMap<String, f32> = ppr_dirty.into_iter().collect();
        assert!(
            dirty_map.contains_key("Charlie"),
            "Charlie must be reached across 2 hops"
        );

        // Compile CSR
        graph.compile_csr();
        assert!(!graph.is_dirty());

        // Clean flat CSR PPR must match results
        let ppr_clean = graph.personalized_pagerank_readonly(&seeds, 3, 0.85, 3);
        let clean_map: std::collections::HashMap<String, f32> = ppr_clean.into_iter().collect();
        assert_eq!(dirty_map.len(), clean_map.len());
        for (k, v) in dirty_map {
            let clean_v = clean_map.get(&k).expect("clean map must contain key");
            assert!(
                (clean_v - v).abs() < 1e-4,
                "Scores between dirty and clean must match"
            );
        }
    }

    #[test]
    fn test_csr_graph_read_snapshot_omits_adjacency_and_preserves_ppr() {
        let mut graph = CsrGraph::new();
        graph.add_edge("Alice", "Bob", "collaborates_with", 1.0, true);
        graph.add_edge("Bob", "Charlie", "manages", 1.0, true);
        graph.compile_csr();

        let snapshot = graph.to_read_snapshot();
        assert!(
            snapshot.adjacency.is_empty(),
            "Read snapshot must have empty adjacency"
        );
        assert_eq!(snapshot.node_count(), 3);
        assert_eq!(snapshot.edge_count(), 4);

        let seeds = [("Alice", 1.0f32)];
        let ppr_original = graph.personalized_pagerank_readonly(&seeds, 3, 0.85, 3);
        let ppr_snapshot = snapshot.personalized_pagerank_readonly(&seeds, 3, 0.85, 3);
        assert_eq!(
            ppr_original, ppr_snapshot,
            "Snapshot PPR must match original graph PPR exactly"
        );
        assert_eq!(ppr_snapshot.len(), 3);
    }

    #[test]
    fn test_csr_graph_find_seed_nodes_empty_guard() {
        let mut graph = CsrGraph::new();
        graph.add_node("".to_string(), "".to_string(), "{}".to_string());
        graph.add_node(
            "Rust".to_string(),
            "Programming Language".to_string(),
            "{}".to_string(),
        );
        graph.compile_csr();

        // Empty string query should not match empty node id or label
        let seeds_empty = graph.find_seed_nodes("", 5);
        assert!(
            seeds_empty.is_empty(),
            "Empty query must not match empty node id/label"
        );

        // Specific query should only match valid non-empty node
        let seeds_rust = graph.find_seed_nodes("Learning Rust today", 5);
        assert_eq!(seeds_rust.len(), 1);
        assert_eq!(seeds_rust[0].0, "Rust");
    }
}
