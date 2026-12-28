// SPDX-License-Identifier: GPL-2.0-only

//! What leaves the studio: the OBJ and MTL text of the carved objects.

mod obj;

pub use obj::{
    MATERIAL_NAME, ObjIndices, ObjPart, SINGLE_OBJECT_NAME, format_g, mtl_text, obj_object_name,
    obj_text, write_obj_mesh,
};
