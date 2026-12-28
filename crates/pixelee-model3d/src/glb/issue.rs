// SPDX-License-Identifier: GPL-2.0-only

//! Message ids for load errors and warnings, shared with the aseprite2 Model Studio strings.

use std::fmt;

/// A load or sampling failure: a message id and, for some, a detail such as an extension name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelIssue {
    pub id: &'static str,
    pub detail: String,
}

impl ModelIssue {
    pub fn new(id: &'static str) -> Self {
        Self {
            id,
            detail: String::new(),
        }
    }
}

impl fmt::Display for ModelIssue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.detail.is_empty() {
            f.write_str(self.id)
        } else {
            write!(f, "{}: {}", self.id, self.detail)
        }
    }
}

impl std::error::Error for ModelIssue {}

pub type Result<T> = std::result::Result<T, ModelIssue>;

/// Fails with `id` unless `ok`.
pub fn require(ok: bool, id: &'static str) -> Result<()> {
    if ok { Ok(()) } else { Err(ModelIssue::new(id)) }
}

macro_rules! ids {
    ($($name:ident = $text:literal;)*) => {
        $(pub const $name: &str = concat!("easymetric_model.issue_", $text);)*
    };
}

ids! {
    PROJECT = "the_saved_easymetric_model_or_settings_are_unr";
    ASSET_VERSION = "this_easymetric_model_uses_an_unsupported_proj";
    SCENE_VERSION = "the_saved_easymetric_setup_uses_an_unsupported";
    SCENE_SIZE = "the_easymetric_setup_exceeds_its_project_stora";
    POSE_TWEAKS = "invalid_pose_tweaks";
    CANCELED = "canceled";
    FILE_SIZE = "glb_must_be_a_valid_file_no_larger_than_32_mib";
    INCOMPLETE = "expected_a_complete_glb_2_0_file";
    PARSE = "could_not_parse_glb_2_0";
    REQUIRED_EXTENSION = "unsupported_required_glb_extension";
    NODE_COUNT = "glb_must_have_1_to_8192_nodes";
    BUFFER_COUNT = "glb_must_contain_one_self_contained_binary_buf";
    EXTERNAL_BUFFER = "glb_contains_an_external_or_truncated_buffer";
    EXTERNAL_IMAGE = "glb_contains_an_external_image";
    BUFFER_VIEW = "glb_contains_an_invalid_or_compressed_buffer_v";
    ACCESSOR_SIZE = "invalid_or_oversized_glb_accessor";
    ACCESSOR = "invalid_glb_accessor";
    ACCESSOR_SPAN = "glb_accessor_exceeds_its_buffer_view";
    SPARSE = "invalid_sparse_glb_accessor";
    SPARSE_INDICES = "invalid_sparse_glb_indices";
    NON_FINITE = "glb_accessor_contains_a_non_finite_value";
    VALIDATION = "glb_data_failed_validation";
    NODE_HIERARCHY = "invalid_glb_node_hierarchy";
    SCENE_HIERARCHY = "invalid_glb_scene_hierarchy";
    VERTEX_LIMIT = "glb_vertex_limit_exceeded";
    TRIANGLE_LIMIT = "glb_exceeds_the_500_000_triangle_limit";
    NO_MESHES = "the_glb_scene_contains_no_triangle_meshes";
    JOINT_LIMIT = "glb_exceeds_the_supported_joint_count";
    INVERSE_BIND = "invalid_glb_inverse_bind_matrices";
    GEOMETRY = "glb_contains_unsupported_or_compressed_geometr";
    ATTRIBUTE_LENGTHS = "glb_vertex_attributes_have_different_lengths";
    MISSING_UV = "textured_glb_is_missing_texture_coordinates";
    MISSING_SKIN_DATA = "glb_skin_is_missing_joint_indices_or_weights";
    SKIN_WEIGHTS = "invalid_glb_skin_weights";
    TRIANGLE_LIST = "invalid_glb_triangle_list";
    INDEX_RANGE = "glb_index_is_out_of_range";
    BASE_COLOR = "invalid_glb_base_color";
    MATERIAL = "invalid_glb_material";
    TEXTURE = "unsupported_embedded_glb_texture";
    TEXTURE_BUDGET = "decoded_textures_exceed_128_mib";
    TEXTURE_SIZE = "an_embedded_texture_exceeds_4096_pixels_per_si";
    PNG = "invalid_embedded_png";
    PNG_PIXELS = "invalid_embedded_png_pixels";
    TEXTURE_FORMAT = "embedded_textures_must_be_png_or_jpeg";
    JPEG = "invalid_embedded_jpeg";
    JPEG_PIXELS = "invalid_embedded_jpeg_pixels";
    CHANNEL = "invalid_glb_animation_channel";
    KEY_COUNTS = "glb_animation_key_counts_differ";
    ANIMATION_SIZE = "glb_animation_data_exceeds_the_supported_size";
    TIMESTAMPS = "glb_timestamps_must_increase_and_be_within_ten";
    COORDINATES = "model_coordinates_are_out_of_range";
    MISSING_JOINT = "glb_vertex_refers_to_a_missing_joint";
    TIMING = "set_a_valid_animation_range_and_frame_rate";
    BAKE_SIZE = "a_bake_may_contain_at_most_256_frames_and_128";
    OUTPUT_SIZE = "output_size_must_be_8_to_512_pixels_per_side";
    ANIMATION_SETTINGS = "invalid_animation_settings";
    MODEL_SETTINGS = "invalid_model_or_camera_settings";
    LIGHTING_SETTINGS = "invalid_lighting_settings";
    LIGHT_COUNT = "at_most_four_lights_are_supported";
    POSE_RANGE = "the_sampled_glb_pose_is_out_of_range";
    SHADING_SETTINGS = "invalid_shading_or_outline_settings";
    KEY_COUNT = "at_most_256_keys_are_supported_per_track";
    MOTION_KEY = "invalid_motion_key";
    SCALE_KEY = "invalid_scale_key";
}

/// Moving a motion key onto a time another key already holds.
pub const KEY_EXISTS: &str = "easymetric_model.key_exists";

/// Pasting a config when the clipboard holds no text.
pub const CLIPBOARD_EMPTY: &str = "easymetric_model.config_clipboard_empty";

/// Warnings: the model loads, but part of it is simplified or left out.
pub mod warning {
    ids! {
        BLEND = "blended_materials_use_a_50_transparency_cutoff";
        TEXTURES_REDUCED = "embedded_textures_reduced_to_fit_memory_budget";
        MORPH_TARGETS = "morph_targets_are_ignored";
        FOUR_WEIGHTS = "only_the_first_four_skin_weights_per_vertex_ar";
        CHANNELS = "unsupported_animation_channels_are_ignored";
    }
}
