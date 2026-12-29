//! Multi-molecule scene manager & Kabsch rigid-body superimposition (`molnova_app::models`).
//!
//! Enables loading multiple structures side-by-side in the same viewport, toggling visibility,
//! assigning distinct display tints, and aligning mobile structures onto a reference model
//! using exact right-handed Kabsch SVD (`det(R) = +1`).

use molnova_core::molecule::Molecule;
use molnova_science::trajectory_analysis::{
    KabschAlignment, TrajectoryAnalysisError, kabsch_align,
};
use std::path::PathBuf;
use std::sync::Arc;

/// A single molecular/crystal structure loaded into the multi-model workspace.
#[derive(Debug, Clone)]
pub struct LoadedModel {
    pub id: u64,
    pub name: String,
    pub molecule: Arc<Molecule>,
    pub source_path: Option<PathBuf>,
    pub visible: bool,
    /// Optional uniform RGB tint `[r, g, b]` for visual comparison (e.g. ref vs aligned mobile).
    pub tint_rgb: Option<[u8; 3]>,
}

/// Workspace container managing one or more simultaneously loaded models.
#[derive(Debug, Clone, Default)]
pub struct ModelManager {
    pub models: Vec<LoadedModel>,
    pub active_index: Option<usize>,
    next_id: u64,
}

impl ModelManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a new model, mark it active, and return its assigned unique ID.
    pub fn push_model(
        &mut self,
        name: impl Into<String>,
        molecule: Arc<Molecule>,
        source_path: Option<PathBuf>,
    ) -> u64 {
        let id = self.next_id + 1;
        self.next_id = id;
        self.models.push(LoadedModel {
            id,
            name: name.into(),
            molecule,
            source_path,
            visible: true,
            tint_rgb: None,
        });
        self.active_index = Some(self.models.len() - 1);
        id
    }

    /// Replace the active model slot (preserves backwards compatibility with single-file opens).
    pub fn replace_active(
        &mut self,
        name: impl Into<String>,
        molecule: Arc<Molecule>,
        source_path: Option<PathBuf>,
    ) -> u64 {
        if let Some(idx) = self.active_index
            && let Some(slot) = self.models.get_mut(idx)
        {
            slot.name = name.into();
            slot.molecule = molecule;
            slot.source_path = source_path;
            slot.visible = true;
            return slot.id;
        }
        self.push_model(name, molecule, source_path)
    }

    pub fn get(&self, id: u64) -> Option<&LoadedModel> {
        self.models.iter().find(|m| m.id == id)
    }

    pub fn get_mut(&mut self, id: u64) -> Option<&mut LoadedModel> {
        self.models.iter_mut().find(|m| m.id == id)
    }

    pub fn active_model(&self) -> Option<&LoadedModel> {
        self.active_index.and_then(|i| self.models.get(i))
    }

    pub fn set_visible(&mut self, id: u64, visible: bool) -> bool {
        if let Some(m) = self.get_mut(id) {
            m.visible = visible;
            return true;
        }
        false
    }

    pub fn remove_model(&mut self, id: u64) -> Option<LoadedModel> {
        let pos = self.models.iter().position(|m| m.id == id)?;
        let removed = self.models.remove(pos);
        self.active_index = if self.models.is_empty() {
            None
        } else {
            Some(self.active_index.unwrap_or(0).min(self.models.len() - 1))
        };
        Some(removed)
    }

    pub fn len(&self) -> usize {
        self.models.len()
    }

    pub fn is_empty(&self) -> bool {
        self.models.is_empty()
    }

    /// Rigidly superimpose `mobile_id` onto `ref_id` via Kabsch SVD (all atoms or explicit index pairs).
    ///
    /// Computes the optimal right-handed rotation `R` (`det(R) = +1`) and translation `t`,
    /// applies `p' = R * p + t` to ALL atoms of `mobile_id`, and returns the full [`KabschAlignment`].
    pub fn superimpose_onto_reference(
        &mut self,
        mobile_id: u64,
        ref_id: u64,
        mobile_indices: Option<&[usize]>,
        ref_indices: Option<&[usize]>,
    ) -> Result<KabschAlignment, TrajectoryAnalysisError> {
        let mob_mol = self
            .get(mobile_id)
            .ok_or(TrajectoryAnalysisError::EmptySelection)?
            .molecule
            .clone();
        let ref_mol = self
            .get(ref_id)
            .ok_or(TrajectoryAnalysisError::EmptySelection)?
            .molecule
            .clone();

        let extract = |mol: &Molecule,
                       idx_opt: Option<&[usize]>|
         -> Result<Vec<[f64; 3]>, TrajectoryAnalysisError> {
            let n = mol.atoms.len();
            match idx_opt {
                Some(indices) => {
                    if indices.is_empty() {
                        return Err(TrajectoryAnalysisError::EmptySelection);
                    }
                    let mut out = Vec::with_capacity(indices.len());
                    for &i in indices {
                        if i >= n {
                            return Err(TrajectoryAnalysisError::SelectionOutOfBounds {
                                index: i,
                                atom_count: n,
                            });
                        }
                        let base = i * 3;
                        out.push([
                            mol.atoms.positions[base],
                            mol.atoms.positions[base + 1],
                            mol.atoms.positions[base + 2],
                        ]);
                    }
                    Ok(out)
                }
                None => {
                    let mut out = Vec::with_capacity(n);
                    for i in 0..n {
                        let base = i * 3;
                        out.push([
                            mol.atoms.positions[base],
                            mol.atoms.positions[base + 1],
                            mol.atoms.positions[base + 2],
                        ]);
                    }
                    Ok(out)
                }
            }
        };

        let mob_pts = extract(&mob_mol, mobile_indices)?;
        let ref_pts = extract(&ref_mol, ref_indices)?;
        let alignment = kabsch_align(&mob_pts, &ref_pts)?;

        let r = alignment.rotation;
        let t = alignment.translation;
        let mut updated = (*mob_mol).clone();
        for chunk in updated.atoms.positions.as_chunks_mut::<3>().0 {
            let x = chunk[0];
            let y = chunk[1];
            let z = chunk[2];
            chunk[0] = r[0][0] * x + r[0][1] * y + r[0][2] * z + t[0];
            chunk[1] = r[1][0] * x + r[1][1] * y + r[1][2] * z + t[1];
            chunk[2] = r[2][0] * x + r[2][1] * y + r[2][2] * z + t[2];
        }
        if let Some(slot) = self.get_mut(mobile_id) {
            slot.molecule = Arc::new(updated);
        }
        Ok(alignment)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use molnova_core::atom::ElementIndex;

    fn make_quad(coords: &[[f64; 3]]) -> Arc<Molecule> {
        let mut mol = Molecule::new();
        let ch = mol.chains.intern("A");
        let rs = mol.residues.intern(ch, 1, ' ', "LIG");
        for (i, c) in coords.iter().enumerate() {
            let nm = mol.atom_names.intern(&format!("C{}", i + 1));
            mol.atoms.positions.extend_from_slice(c);
            mol.atoms.elements.push(ElementIndex(6));
            mol.atoms.name_indices.push(nm);
            mol.atoms.residue_indices.push(rs);
            mol.atoms.chain_indices.push(ch);
        }
        Arc::new(mol)
    }

    #[test]
    fn multi_model_superimpose_recovers_exact_zero_rmsd() {
        let ref_coords = [
            [0.0, 0.0, 0.0],
            [1.5, 0.2, 0.0],
            [0.3, 1.4, 0.1],
            [1.1, 0.8, 1.3],
        ];
        // Rotate 90 deg around Z and translate by (10, -4, 7)
        let mob_coords: Vec<[f64; 3]> = ref_coords
            .iter()
            .map(|p| [-p[1] + 10.0, p[0] - 4.0, p[2] + 7.0])
            .collect();

        let mut mgr = ModelManager::new();
        let id_ref = mgr.push_model("reference", make_quad(&ref_coords), None);
        let id_mob = mgr.push_model("mobile", make_quad(&mob_coords), None);
        assert_eq!(mgr.len(), 2);

        let aln = mgr
            .superimpose_onto_reference(id_mob, id_ref, None, None)
            .expect("Kabsch superimposition succeeds");
        assert!(aln.rmsd_angstrom < 1e-10, "RMSD={}", aln.rmsd_angstrom);

        let aligned_mob = &mgr.get(id_mob).unwrap().molecule.atoms.positions;
        for (i, r) in ref_coords.iter().enumerate() {
            let dx = (aligned_mob[i * 3] - r[0]).abs();
            let dy = (aligned_mob[i * 3 + 1] - r[1]).abs();
            let dz = (aligned_mob[i * 3 + 2] - r[2]).abs();
            assert!(dx < 1e-10 && dy < 1e-10 && dz < 1e-10);
        }

        assert!(mgr.set_visible(id_mob, false));
        assert!(!mgr.get(id_mob).unwrap().visible);
        assert!(mgr.remove_model(id_ref).is_some());
        assert_eq!(mgr.len(), 1);
    }
}
