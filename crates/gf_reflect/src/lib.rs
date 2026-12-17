//! Engine-owned reflection for the world and editor inspector.
//!
//! Layer L2 (`docs/architecture.md` section 4.3, ADR 0002, ADR 0008).
//!
//! Owns: [`ReflectValue`], [`FieldAttrs`], [`FieldInfo`], [`TypeInfo`],
//! [`ReflectError`], the [`Reflect`] trait, and declarative helper macros for
//! structs and unit enums.
//!
//! Must not: depend on `wgpu`, `winit`, `egui`, or any ECS/render crate.

use gf_core::fixed::Vec2Fx;
use gf_core::ids::{AssetId, SimId};

/// Errors produced when inspecting or applying reflected values.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ReflectError {
    /// No field with the requested name exists on the target type.
    #[error("unknown field `{field}` on `{type_name}`")]
    UnknownField {
        /// Reflected type name.
        type_name: &'static str,
        /// Field name that was requested.
        field: String,
    },

    /// The supplied [`ReflectValue`] variant did not match the target field's type.
    #[error("type mismatch for `{type_name}.{field}`: expected {expected}")]
    TypeMismatch {
        /// Reflected type name.
        type_name: &'static str,
        /// Field name.
        field: &'static str,
        /// Human-readable expected type name.
        expected: &'static str,
    },

    /// A unit enum variant name was not recognized.
    #[error("invalid enum variant `{variant}` for `{type_name}`")]
    InvalidVariant {
        /// Enum type name.
        type_name: &'static str,
        /// Variant string that failed to match.
        variant: String,
    },

    /// A component or type was not found in the registry or on the entity.
    #[error("unregistered or missing type `{0}`")]
    MissingType(String),
}

/// A dynamically typed, editor-inspectable value.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum ReflectValue {
    /// Boolean flag.
    Bool(bool),
    /// Signed 32-bit integer (including fixed-point raw sub-units).
    I32(i32),
    /// Unsigned 32-bit integer.
    U32(u32),
    /// Unsigned 16-bit integer.
    U16(u16),
    /// Unsigned 8-bit integer.
    U8(u8),
    /// 32-bit float.
    F32(f32),
    /// UTF-8 string.
    String(String),
    /// Fixed-point 2D world vector (`256` sub-units per unit).
    Vec2Fx(Vec2Fx),
    /// Packed sRGB RGBA8 color `[r, g, b, a]`.
    Rgba8([u8; 4]),
    /// Optional packed sRGB RGBA8 color (e.g. a field that may be unset).
    OptionRgba8(Option<[u8; 4]>),
    /// Stable asset UUID.
    AssetId(AssetId),
    /// Deterministic simulation entity identity.
    SimId(SimId),
    /// Optional simulation identity (e.g. `Camera25::follow`).
    OptionSimId(Option<SimId>),
    /// Unit enum variant plus its allowed variant names.
    Enum {
        /// Currently selected variant name.
        variant: String,
        /// All valid variant names for this enum.
        variants: &'static [&'static str],
    },
    /// Named struct fields.
    Struct(Vec<(&'static str, ReflectValue)>),
    /// Homogeneous or heterogeneous list.
    List(Vec<ReflectValue>),
}

/// Editor/inspector metadata attributes for a reflected field.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FieldAttrs {
    /// Minimum numeric value (in display units).
    pub min: Option<f64>,
    /// Maximum numeric value (in display units).
    pub max: Option<f64>,
    /// Step size for drag widgets.
    pub step: Option<f64>,
    /// Unit suffix shown in the inspector (e.g. `"fx"`, `"u"`, `"px"`).
    pub unit: Option<&'static str>,
    /// When `true`, the inspector renders the field as read-only.
    pub readonly: bool,
    /// When `true`, the inspector hides this field (e.g. `PreviousTransform`).
    pub hidden: bool,
    /// When `true`, mutating this field affects deterministic simulation state.
    pub affects_sim: bool,
}

impl FieldAttrs {
    /// Const-friendly default attributes for static [`FieldInfo`] tables.
    #[must_use]
    pub const fn const_default() -> Self {
        Self {
            min: None,
            max: None,
            step: None,
            unit: None,
            readonly: false,
            hidden: false,
            affects_sim: false,
        }
    }
}

/// Static metadata for one field of a reflected struct.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FieldInfo {
    /// Field identifier.
    pub name: &'static str,
    /// Inspector metadata attributes.
    pub attrs: FieldAttrs,
}

/// Static metadata for a reflected type.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TypeInfo {
    /// Short type name (e.g. `"Transform25"`).
    pub type_name: &'static str,
    /// Ordered field metadata (empty for unit enums, primitives, or newtypes).
    pub fields: &'static [FieldInfo],
}

/// Trait implemented by engine and game types that can be inspected and edited
/// dynamically by the editor and reflection registry.
pub trait Reflect: 'static {
    /// Static type and field metadata.
    fn type_info() -> &'static TypeInfo
    where
        Self: Sized;

    /// Converts `self` into a [`ReflectValue`].
    fn to_reflect(&self) -> ReflectValue;

    /// Replaces `self` from a [`ReflectValue`].
    ///
    /// # Errors
    ///
    /// Returns [`ReflectError`] if the value shape or variant does not match `Self`.
    fn apply_reflect(&mut self, value: &ReflectValue) -> Result<(), ReflectError>;

    /// Updates a single named field on `self`.
    ///
    /// # Errors
    ///
    /// Returns [`ReflectError::UnknownField`] for non-struct types or unknown fields,
    /// or [`ReflectError::TypeMismatch`] if the value type does not match.
    fn apply_field(&mut self, field: &str, value: &ReflectValue) -> Result<(), ReflectError> {
        let _ = value;
        Err(ReflectError::UnknownField {
            type_name: std::any::type_name::<Self>(),
            field: field.to_owned(),
        })
    }
}

macro_rules! impl_primitive_reflect {
    ($ty:ty, $name:literal, $variant:ident, $expected:literal) => {
        impl Reflect for $ty {
            fn type_info() -> &'static TypeInfo {
                static INFO: TypeInfo = TypeInfo {
                    type_name: $name,
                    fields: &[],
                };
                &INFO
            }

            fn to_reflect(&self) -> ReflectValue {
                ReflectValue::$variant(self.clone())
            }

            fn apply_reflect(&mut self, value: &ReflectValue) -> Result<(), ReflectError> {
                match value {
                    ReflectValue::$variant(v) => {
                        *self = v.clone();
                        Ok(())
                    }
                    _ => Err(ReflectError::TypeMismatch {
                        type_name: $name,
                        field: "self",
                        expected: $expected,
                    }),
                }
            }
        }
    };
}

impl_primitive_reflect!(bool, "bool", Bool, "bool");
impl_primitive_reflect!(i32, "i32", I32, "i32");
impl_primitive_reflect!(u32, "u32", U32, "u32");
impl_primitive_reflect!(u16, "u16", U16, "u16");
impl_primitive_reflect!(u8, "u8", U8, "u8");
impl_primitive_reflect!(f32, "f32", F32, "f32");
impl_primitive_reflect!(String, "String", String, "String");
impl_primitive_reflect!(Vec2Fx, "Vec2Fx", Vec2Fx, "Vec2Fx");
impl_primitive_reflect!(AssetId, "AssetId", AssetId, "AssetId");
impl_primitive_reflect!(SimId, "SimId", SimId, "SimId");
impl_primitive_reflect!(Option<SimId>, "Option<SimId>", OptionSimId, "Option<SimId>");
impl_primitive_reflect!(
    Option<[u8; 4]>,
    "Option<Rgba8>",
    OptionRgba8,
    "Option<Rgba8>"
);

impl Reflect for [u8; 4] {
    fn type_info() -> &'static TypeInfo {
        static INFO: TypeInfo = TypeInfo {
            type_name: "Rgba8",
            fields: &[],
        };
        &INFO
    }

    fn to_reflect(&self) -> ReflectValue {
        ReflectValue::Rgba8(*self)
    }

    fn apply_reflect(&mut self, value: &ReflectValue) -> Result<(), ReflectError> {
        match value {
            ReflectValue::Rgba8(v) => {
                *self = *v;
                Ok(())
            }
            _ => Err(ReflectError::TypeMismatch {
                type_name: "Rgba8",
                field: "self",
                expected: "Rgba8",
            }),
        }
    }
}

/// Implements [`Reflect`] for a struct with named fields and per-field [`FieldAttrs`].
#[macro_export]
macro_rules! impl_reflect_struct {
    (
        $ty:ty,
        $type_name:literal,
        [ $( ($field:ident, $attrs:expr) ),* $(,)? ]
    ) => {
        impl $crate::Reflect for $ty {
            fn type_info() -> &'static $crate::TypeInfo {
                static FIELDS: &[$crate::FieldInfo] = &[
                    $(
                        $crate::FieldInfo {
                            name: stringify!($field),
                            attrs: $attrs,
                        },
                    )*
                ];
                static INFO: $crate::TypeInfo = $crate::TypeInfo {
                    type_name: $type_name,
                    fields: FIELDS,
                };
                &INFO
            }

            fn to_reflect(&self) -> $crate::ReflectValue {
                $crate::ReflectValue::Struct(vec![
                    $( (stringify!($field), $crate::Reflect::to_reflect(&self.$field)), )*
                ])
            }

            fn apply_reflect(&mut self, value: &$crate::ReflectValue) -> Result<(), $crate::ReflectError> {
                match value {
                    $crate::ReflectValue::Struct(entries) => {
                        for (name, val) in entries {
                            self.apply_field(name, val)?;
                        }
                        Ok(())
                    }
                    _ => Err($crate::ReflectError::TypeMismatch {
                        type_name: $type_name,
                        field: "self",
                        expected: $type_name,
                    }),
                }
            }

            fn apply_field(
                &mut self,
                field: &str,
                value: &$crate::ReflectValue,
            ) -> Result<(), $crate::ReflectError> {
                match field {
                    $(
                        stringify!($field) => $crate::Reflect::apply_reflect(&mut self.$field, value),
                    )*
                    other => Err($crate::ReflectError::UnknownField {
                        type_name: $type_name,
                        field: other.to_owned(),
                    }),
                }
            }
        }
    };
}

/// Implements [`Reflect`] for a unit-variant enum.
#[macro_export]
macro_rules! impl_reflect_unit_enum {
    ($ty:ty, $type_name:literal, [ $( $variant:ident ),* $(,)? ]) => {
        impl $crate::Reflect for $ty {
            fn type_info() -> &'static $crate::TypeInfo {
                static INFO: $crate::TypeInfo = $crate::TypeInfo {
                    type_name: $type_name,
                    fields: &[],
                };
                &INFO
            }

            fn to_reflect(&self) -> $crate::ReflectValue {
                static VARIANTS: &[&str] = &[ $( stringify!($variant), )* ];
                let variant = match self {
                    $( Self::$variant => stringify!($variant).to_owned(), )*
                };
                $crate::ReflectValue::Enum {
                    variant,
                    variants: VARIANTS,
                }
            }

            fn apply_reflect(&mut self, value: &$crate::ReflectValue) -> Result<(), $crate::ReflectError> {
                match value {
                    $crate::ReflectValue::Enum { variant, .. } => match variant.as_str() {
                        $(
                            stringify!($variant) => {
                                *self = Self::$variant;
                                Ok(())
                            }
                        )*
                        other => Err($crate::ReflectError::InvalidVariant {
                            type_name: $type_name,
                            variant: other.to_owned(),
                        }),
                    },
                    _ => Err($crate::ReflectError::TypeMismatch {
                        type_name: $type_name,
                        field: "self",
                        expected: $type_name,
                    }),
                }
            }
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    enum Kind {
        #[default]
        Alpha,
        Beta,
    }

    impl_reflect_unit_enum!(Kind, "Kind", [Alpha, Beta]);

    #[derive(Clone, Debug, PartialEq)]
    struct Sample {
        pos: Vec2Fx,
        count: u32,
        kind: Kind,
    }

    impl_reflect_struct!(
        Sample,
        "Sample",
        [
            (
                pos,
                FieldAttrs {
                    affects_sim: true,
                    unit: Some("fx"),
                    ..FieldAttrs::const_default()
                }
            ),
            (
                count,
                FieldAttrs {
                    min: Some(0.0),
                    max: Some(100.0),
                    ..FieldAttrs::const_default()
                }
            ),
            (kind, FieldAttrs::const_default()),
        ]
    );

    #[test]
    fn struct_reflection_reads_and_applies_fields() {
        let mut s = Sample {
            pos: Vec2Fx::new(256, 512),
            count: 3,
            kind: Kind::Alpha,
        };
        assert_eq!(Sample::type_info().fields.len(), 3);
        assert!(Sample::type_info().fields[0].attrs.affects_sim);

        s.apply_field("count", &ReflectValue::U32(42))
            .expect("apply u32");
        assert_eq!(s.count, 42);

        s.apply_field(
            "kind",
            &ReflectValue::Enum {
                variant: "Beta".to_owned(),
                variants: &["Alpha", "Beta"],
            },
        )
        .expect("apply enum");
        assert_eq!(s.kind, Kind::Beta);

        let err = s
            .apply_field("missing", &ReflectValue::U32(1))
            .expect_err("unknown field");
        assert!(matches!(err, ReflectError::UnknownField { .. }));
    }
}
