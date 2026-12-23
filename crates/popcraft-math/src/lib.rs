pub mod bbox;
pub mod collision;
pub mod kinematics;
pub mod vec;

pub use bbox::{BBox2, BBox3};
pub use collision::{segment_intersects_triangle, triangles_intersect};
pub use kinematics::{
    BoxFoldState, ParallelFoldState, VFoldState, base_page_basis, base_page_point,
    solve_asymmetric_vfold, solve_parallel_box_fold, solve_symmetric_parallel_fold,
    solve_symmetric_vfold,
};
pub use vec::{Vec2, Vec3};
