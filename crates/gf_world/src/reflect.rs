//! Component reflection and runtime type registry for `gf_world` (ADR 0008).
//!
//! Keeps `bevy_ecs` behind the `gf_world` facade while allowing higher layers
//! (`gf_app`, `gf_editor`) to inspect and mutate registered components by name.

use std::collections::BTreeMap;

use gf_cellgrid::color::Rgba8;
use gf_reflect::{
    FieldAttrs, FieldInfo, Reflect, ReflectError, ReflectValue, TypeInfo, impl_reflect_struct,
    impl_reflect_unit_enum,
};

use crate::camera::{Camera25, CameraSnap};
use crate::components::{
    Collider, Identity, Light25, LightKind, Material, Name, PaintedLayer, PreviousTransform,
    Sprite, TileLayer, Transform25,
};
use crate::ecs::{Component, Entity, Mutable, Resource, World};

impl Reflect for Name {
    fn type_info() -> &'static TypeInfo {
        static FIELDS: &[FieldInfo] = &[FieldInfo {
            name: "name",
            attrs: FieldAttrs {
                min: None,
                max: None,
                step: None,
                unit: None,
                readonly: false,
                hidden: false,
                affects_sim: false,
            },
        }];
        static INFO: TypeInfo = TypeInfo {
            type_name: "Name",
            fields: FIELDS,
        };
        &INFO
    }

    fn to_reflect(&self) -> ReflectValue {
        ReflectValue::Struct(vec![("name", ReflectValue::String(self.0.clone()))])
    }

    fn apply_reflect(&mut self, value: &ReflectValue) -> Result<(), ReflectError> {
        match value {
            ReflectValue::Struct(entries) => {
                for (name, val) in entries {
                    self.apply_field(name, val)?;
                }
                Ok(())
            }
            _ => Err(ReflectError::TypeMismatch {
                type_name: "Name",
                field: "self",
                expected: "Name",
            }),
        }
    }

    fn apply_field(&mut self, field: &str, value: &ReflectValue) -> Result<(), ReflectError> {
        match field {
            "name" => match value {
                ReflectValue::String(s) => {
                    self.0.clone_from(s);
                    Ok(())
                }
                _ => Err(ReflectError::TypeMismatch {
                    type_name: "Name",
                    field: "name",
                    expected: "String",
                }),
            },
            other => Err(ReflectError::UnknownField {
                type_name: "Name",
                field: other.to_owned(),
            }),
        }
    }
}

impl Reflect for Identity {
    fn type_info() -> &'static TypeInfo {
        static FIELDS: &[FieldInfo] = &[FieldInfo {
            name: "id",
            attrs: FieldAttrs {
                readonly: true,
                ..FieldAttrs {
                    min: None,
                    max: None,
                    step: None,
                    unit: None,
                    readonly: true,
                    hidden: false,
                    affects_sim: false,
                }
            },
        }];
        static INFO: TypeInfo = TypeInfo {
            type_name: "Identity",
            fields: FIELDS,
        };
        &INFO
    }

    fn to_reflect(&self) -> ReflectValue {
        ReflectValue::Struct(vec![("id", ReflectValue::SimId(self.0))])
    }

    fn apply_reflect(&mut self, value: &ReflectValue) -> Result<(), ReflectError> {
        match value {
            ReflectValue::Struct(entries) => {
                for (name, val) in entries {
                    self.apply_field(name, val)?;
                }
                Ok(())
            }
            _ => Err(ReflectError::TypeMismatch {
                type_name: "Identity",
                field: "self",
                expected: "Identity",
            }),
        }
    }

    fn apply_field(&mut self, field: &str, value: &ReflectValue) -> Result<(), ReflectError> {
        match field {
            "id" => match value {
                ReflectValue::SimId(id) => {
                    self.0 = *id;
                    Ok(())
                }
                _ => Err(ReflectError::TypeMismatch {
                    type_name: "Identity",
                    field: "id",
                    expected: "SimId",
                }),
            },
            other => Err(ReflectError::UnknownField {
                type_name: "Identity",
                field: other.to_owned(),
            }),
        }
    }
}

impl_reflect_struct!(
    Transform25,
    "Transform25",
    [
        (
            position,
            FieldAttrs {
                min: None,
                max: None,
                step: None,
                unit: Some("u"),
                readonly: false,
                hidden: false,
                affects_sim: true,
            }
        ),
        (
            height,
            FieldAttrs {
                min: None,
                max: None,
                step: Some(16.0),
                unit: Some("fx"),
                readonly: false,
                hidden: false,
                affects_sim: true,
            }
        ),
    ]
);

impl Reflect for PreviousTransform {
    fn type_info() -> &'static TypeInfo {
        static FIELDS: &[FieldInfo] = &[FieldInfo {
            name: "previous",
            attrs: FieldAttrs {
                min: None,
                max: None,
                step: None,
                unit: None,
                readonly: true,
                hidden: true,
                affects_sim: false,
            },
        }];
        static INFO: TypeInfo = TypeInfo {
            type_name: "PreviousTransform",
            fields: FIELDS,
        };
        &INFO
    }

    fn to_reflect(&self) -> ReflectValue {
        ReflectValue::Struct(vec![("previous", self.0.to_reflect())])
    }

    fn apply_reflect(&mut self, value: &ReflectValue) -> Result<(), ReflectError> {
        match value {
            ReflectValue::Struct(entries) => {
                for (name, val) in entries {
                    self.apply_field(name, val)?;
                }
                Ok(())
            }
            _ => Err(ReflectError::TypeMismatch {
                type_name: "PreviousTransform",
                field: "self",
                expected: "PreviousTransform",
            }),
        }
    }

    fn apply_field(&mut self, field: &str, value: &ReflectValue) -> Result<(), ReflectError> {
        match field {
            "previous" => self.0.apply_reflect(value),
            other => Err(ReflectError::UnknownField {
                type_name: "PreviousTransform",
                field: other.to_owned(),
            }),
        }
    }
}

impl_reflect_struct!(
    Sprite,
    "Sprite",
    [
        (
            sheet,
            FieldAttrs {
                min: None,
                max: None,
                step: None,
                unit: None,
                readonly: true,
                hidden: false,
                affects_sim: false,
            }
        ),
        (
            frame,
            FieldAttrs {
                min: Some(0.0),
                max: Some(1024.0),
                step: Some(1.0),
                unit: None,
                readonly: false,
                hidden: false,
                affects_sim: false,
            }
        ),
        (
            size,
            FieldAttrs {
                min: Some(0.0),
                max: None,
                step: None,
                unit: Some("u"),
                readonly: false,
                hidden: false,
                affects_sim: true,
            }
        ),
    ]
);

impl Reflect for TileLayer {
    fn type_info() -> &'static TypeInfo {
        static FIELDS: &[FieldInfo] = &[
            FieldInfo {
                name: "tileset",
                attrs: FieldAttrs {
                    min: None,
                    max: None,
                    step: None,
                    unit: None,
                    readonly: true,
                    hidden: false,
                    affects_sim: false,
                },
            },
            FieldInfo {
                name: "columns",
                attrs: FieldAttrs {
                    min: Some(1.0),
                    max: None,
                    step: Some(1.0),
                    unit: None,
                    readonly: true,
                    hidden: false,
                    affects_sim: false,
                },
            },
            FieldInfo {
                name: "height",
                attrs: FieldAttrs {
                    min: None,
                    max: None,
                    step: Some(16.0),
                    unit: Some("fx"),
                    readonly: false,
                    hidden: false,
                    affects_sim: false,
                },
            },
            FieldInfo {
                name: "tile_count",
                attrs: FieldAttrs {
                    min: None,
                    max: None,
                    step: None,
                    unit: None,
                    readonly: true,
                    hidden: false,
                    affects_sim: false,
                },
            },
        ];
        static INFO: TypeInfo = TypeInfo {
            type_name: "TileLayer",
            fields: FIELDS,
        };
        &INFO
    }

    fn to_reflect(&self) -> ReflectValue {
        ReflectValue::Struct(vec![
            ("tileset", ReflectValue::AssetId(self.tileset)),
            ("columns", ReflectValue::U32(self.columns)),
            ("height", ReflectValue::I32(self.height)),
            (
                "tile_count",
                ReflectValue::U32(u32::try_from(self.tiles.len()).unwrap_or(u32::MAX)),
            ),
        ])
    }

    fn apply_reflect(&mut self, value: &ReflectValue) -> Result<(), ReflectError> {
        match value {
            ReflectValue::Struct(entries) => {
                for (name, val) in entries {
                    if *name == "tile_count" {
                        continue;
                    }
                    self.apply_field(name, val)?;
                }
                Ok(())
            }
            _ => Err(ReflectError::TypeMismatch {
                type_name: "TileLayer",
                field: "self",
                expected: "TileLayer",
            }),
        }
    }

    fn apply_field(&mut self, field: &str, value: &ReflectValue) -> Result<(), ReflectError> {
        match field {
            "tileset" => match value {
                ReflectValue::AssetId(id) => {
                    self.tileset = *id;
                    Ok(())
                }
                _ => Err(ReflectError::TypeMismatch {
                    type_name: "TileLayer",
                    field: "tileset",
                    expected: "AssetId",
                }),
            },
            "columns" => match value {
                ReflectValue::U32(cols) => {
                    self.columns = *cols;
                    Ok(())
                }
                _ => Err(ReflectError::TypeMismatch {
                    type_name: "TileLayer",
                    field: "columns",
                    expected: "u32",
                }),
            },
            "height" => match value {
                ReflectValue::I32(h) => {
                    self.height = *h;
                    Ok(())
                }
                _ => Err(ReflectError::TypeMismatch {
                    type_name: "TileLayer",
                    field: "height",
                    expected: "i32",
                }),
            },
            "tile_count" => Ok(()),
            other => Err(ReflectError::UnknownField {
                type_name: "TileLayer",
                field: other.to_owned(),
            }),
        }
    }
}

impl_reflect_struct!(
    PaintedLayer,
    "PaintedLayer",
    [
        (
            texture_set,
            FieldAttrs {
                min: None,
                max: None,
                step: None,
                unit: None,
                readonly: true,
                hidden: false,
                affects_sim: false,
            }
        ),
        (
            size,
            FieldAttrs {
                min: Some(0.0),
                max: None,
                step: None,
                unit: Some("u"),
                readonly: false,
                hidden: false,
                affects_sim: true,
            }
        ),
    ]
);

impl_reflect_struct!(
    Material,
    "Material",
    [
        (
            glyph_material,
            FieldAttrs {
                min: None,
                max: None,
                step: None,
                unit: None,
                readonly: true,
                hidden: false,
                affects_sim: false,
            }
        ),
        (
            surface,
            FieldAttrs {
                min: Some(0.0),
                max: Some(255.0),
                step: Some(1.0),
                unit: None,
                readonly: false,
                hidden: false,
                affects_sim: false,
            }
        ),
    ]
);

impl_reflect_unit_enum!(LightKind, "LightKind", [Ambient, Point, Directional]);

impl Reflect for Light25 {
    fn type_info() -> &'static TypeInfo {
        static FIELDS: &[FieldInfo] = &[
            FieldInfo {
                name: "kind",
                attrs: FieldAttrs {
                    min: None,
                    max: None,
                    step: None,
                    unit: None,
                    readonly: false,
                    hidden: false,
                    affects_sim: false,
                },
            },
            FieldInfo {
                name: "radius",
                attrs: FieldAttrs {
                    min: Some(0.0),
                    max: Some(65536.0),
                    step: Some(32.0),
                    unit: Some("fx"),
                    readonly: false,
                    hidden: false,
                    affects_sim: false,
                },
            },
            FieldInfo {
                name: "intensity",
                attrs: FieldAttrs {
                    min: Some(0.0),
                    max: Some(255.0),
                    step: Some(1.0),
                    unit: None,
                    readonly: false,
                    hidden: false,
                    affects_sim: false,
                },
            },
            FieldInfo {
                name: "colour",
                attrs: FieldAttrs {
                    min: None,
                    max: None,
                    step: None,
                    unit: None,
                    readonly: false,
                    hidden: false,
                    affects_sim: false,
                },
            },
            FieldInfo {
                name: "ground_colour",
                attrs: FieldAttrs {
                    min: None,
                    max: None,
                    step: None,
                    unit: None,
                    readonly: false,
                    hidden: false,
                    affects_sim: false,
                },
            },
        ];
        static INFO: TypeInfo = TypeInfo {
            type_name: "Light25",
            fields: FIELDS,
        };
        &INFO
    }

    fn to_reflect(&self) -> ReflectValue {
        ReflectValue::Struct(vec![
            ("kind", self.kind.to_reflect()),
            ("radius", ReflectValue::I32(self.radius)),
            ("intensity", ReflectValue::U8(self.intensity)),
            (
                "colour",
                ReflectValue::Rgba8([self.colour.r, self.colour.g, self.colour.b, self.colour.a]),
            ),
            (
                "ground_colour",
                ReflectValue::OptionRgba8(
                    self.ground_colour
                        .map(|colour| [colour.r, colour.g, colour.b, colour.a]),
                ),
            ),
        ])
    }

    fn apply_reflect(&mut self, value: &ReflectValue) -> Result<(), ReflectError> {
        match value {
            ReflectValue::Struct(entries) => {
                for (name, val) in entries {
                    self.apply_field(name, val)?;
                }
                Ok(())
            }
            _ => Err(ReflectError::TypeMismatch {
                type_name: "Light25",
                field: "self",
                expected: "Light25",
            }),
        }
    }

    fn apply_field(&mut self, field: &str, value: &ReflectValue) -> Result<(), ReflectError> {
        match field {
            "kind" => self.kind.apply_reflect(value),
            "radius" => match value {
                ReflectValue::I32(r) => {
                    self.radius = *r;
                    Ok(())
                }
                _ => Err(ReflectError::TypeMismatch {
                    type_name: "Light25",
                    field: "radius",
                    expected: "i32",
                }),
            },
            "intensity" => match value {
                ReflectValue::U8(i) => {
                    self.intensity = *i;
                    Ok(())
                }
                _ => Err(ReflectError::TypeMismatch {
                    type_name: "Light25",
                    field: "intensity",
                    expected: "u8",
                }),
            },
            "colour" => match value {
                ReflectValue::Rgba8([r, g, b, a]) => {
                    self.colour = Rgba8::new(*r, *g, *b, *a);
                    Ok(())
                }
                _ => Err(ReflectError::TypeMismatch {
                    type_name: "Light25",
                    field: "colour",
                    expected: "Rgba8",
                }),
            },
            "ground_colour" => match value {
                ReflectValue::OptionRgba8(opt) => {
                    self.ground_colour = opt.map(|[r, g, b, a]| Rgba8::new(r, g, b, a));
                    Ok(())
                }
                _ => Err(ReflectError::TypeMismatch {
                    type_name: "Light25",
                    field: "ground_colour",
                    expected: "Option<Rgba8>",
                }),
            },
            other => Err(ReflectError::UnknownField {
                type_name: "Light25",
                field: other.to_owned(),
            }),
        }
    }
}

impl_reflect_struct!(
    Collider,
    "Collider",
    [(
        half,
        FieldAttrs {
            min: Some(0.0),
            max: None,
            step: None,
            unit: Some("u"),
            readonly: false,
            hidden: false,
            affects_sim: true,
        }
    )]
);

impl_reflect_unit_enum!(CameraSnap, "CameraSnap", [None, ToCell, ToQuarter]);

impl_reflect_struct!(
    Camera25,
    "Camera25",
    [
        (
            position,
            FieldAttrs {
                min: None,
                max: None,
                step: None,
                unit: Some("u"),
                readonly: false,
                hidden: false,
                affects_sim: true,
            }
        ),
        (
            height,
            FieldAttrs {
                min: None,
                max: None,
                step: Some(16.0),
                unit: Some("fx"),
                readonly: false,
                hidden: false,
                affects_sim: true,
            }
        ),
        (
            zoom,
            FieldAttrs {
                min: Some(0.25),
                max: Some(8.0),
                step: Some(0.05),
                unit: Some("x"),
                readonly: false,
                hidden: false,
                affects_sim: false,
            }
        ),
        (
            follow,
            FieldAttrs {
                min: None,
                max: None,
                step: None,
                unit: None,
                readonly: true,
                hidden: false,
                affects_sim: true,
            }
        ),
        (
            smoothing,
            FieldAttrs {
                min: Some(0.0),
                max: Some(60.0),
                step: Some(0.5),
                unit: None,
                readonly: false,
                hidden: false,
                affects_sim: false,
            }
        ),
        (
            snap,
            FieldAttrs {
                min: None,
                max: None,
                step: None,
                unit: None,
                readonly: false,
                hidden: false,
                affects_sim: false,
            }
        ),
    ]
);

/// A reflected component snapshot attached to an inspected entity.
#[derive(Clone, Debug, PartialEq)]
pub struct InspectedComponent {
    /// Registered type metadata.
    pub info: &'static TypeInfo,
    /// Current field values.
    pub value: ReflectValue,
}

struct ComponentOps {
    info: &'static TypeInfo,
    get: fn(&World, Entity) -> Option<ReflectValue>,
    apply_field: fn(&mut World, Entity, &str, &ReflectValue) -> Result<(), ReflectError>,
}

/// Registry of ECS components that can be inspected and edited dynamically.
#[derive(Resource, Default)]
pub struct TypeRegistry {
    components: BTreeMap<&'static str, ComponentOps>,
}

impl TypeRegistry {
    /// Creates an empty registry.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a registry pre-populated with all core `gf_world` components.
    #[must_use]
    pub fn with_core_components() -> Self {
        let mut registry = Self::new();
        registry.register_component::<Identity>();
        registry.register_component::<Name>();
        registry.register_component::<Transform25>();
        registry.register_component::<PreviousTransform>();
        registry.register_component::<Sprite>();
        registry.register_component::<TileLayer>();
        registry.register_component::<Material>();
        registry.register_component::<Light25>();
        registry.register_component::<Collider>();
        registry.register_component::<Camera25>();
        registry
    }

    /// Registers a component type `C` for inspection and editing.
    pub fn register_component<C: Component<Mutability = Mutable> + Reflect>(&mut self) {
        let info = C::type_info();
        self.components.insert(
            info.type_name,
            ComponentOps {
                info,
                get: |world, entity| world.get::<C>(entity).map(Reflect::to_reflect),
                apply_field: |world, entity, field, value| {
                    let mut comp = world.get_mut::<C>(entity).ok_or_else(|| {
                        ReflectError::MissingType(C::type_info().type_name.into())
                    })?;
                    comp.apply_field(field, value)
                },
            },
        );
    }

    /// Inspects all registered components present on `entity`, in deterministic name order.
    #[must_use]
    pub fn inspect_entity(&self, world: &World, entity: Entity) -> Vec<InspectedComponent> {
        self.components
            .values()
            .filter_map(|ops| {
                (ops.get)(world, entity).map(|value| InspectedComponent {
                    info: ops.info,
                    value,
                })
            })
            .collect()
    }

    /// Reads one field from a registered component on `entity`.
    #[must_use]
    pub fn read_component_field(
        &self,
        world: &World,
        entity: Entity,
        type_name: &str,
        field: &str,
    ) -> Option<ReflectValue> {
        let ops = self.components.get(type_name)?;
        let ReflectValue::Struct(fields) = (ops.get)(world, entity)? else {
            return None;
        };
        fields
            .into_iter()
            .find(|(name, _)| *name == field)
            .map(|(_, val)| val)
    }

    /// Applies one field edit to a registered component on `entity`.
    ///
    /// # Errors
    ///
    /// Returns [`ReflectError`] if the component is unregistered, missing from
    /// `entity`, or if the field name or value type does not match.
    pub fn apply_component_field(
        &self,
        world: &mut World,
        entity: Entity,
        type_name: &str,
        field: &str,
        value: &ReflectValue,
    ) -> Result<(), ReflectError> {
        let ops = self
            .components
            .get(type_name)
            .ok_or_else(|| ReflectError::MissingType(type_name.to_owned()))?;
        (ops.apply_field)(world, entity, field, value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gf_core::fixed::Vec2Fx;
    use gf_core::ids::SimId;

    #[test]
    fn core_registry_inspects_and_mutates_entity_components() {
        let registry = TypeRegistry::with_core_components();
        let mut world = World::new();
        let entity = world
            .spawn((
                Identity(SimId::new(1)),
                Transform25::at(Vec2Fx::new(256, 512)),
                Light25 {
                    kind: LightKind::Point,
                    radius: 1024,
                    intensity: 200,
                    colour: Rgba8::new(255, 200, 128, 255),
                    ground_colour: None,
                },
            ))
            .id();

        let inspected = registry.inspect_entity(&world, entity);
        let names: Vec<&str> = inspected.iter().map(|c| c.info.type_name).collect();
        assert_eq!(names, vec!["Identity", "Light25", "Transform25"]);

        registry
            .apply_component_field(
                &mut world,
                entity,
                "Transform25",
                "position",
                &ReflectValue::Vec2Fx(Vec2Fx::new(768, 256)),
            )
            .expect("update Transform25.position");
        assert_eq!(
            world
                .get::<Transform25>(entity)
                .expect("transform")
                .position,
            Vec2Fx::new(768, 256)
        );

        registry
            .apply_component_field(
                &mut world,
                entity,
                "Light25",
                "intensity",
                &ReflectValue::U8(90),
            )
            .expect("update Light25.intensity");
        assert_eq!(world.get::<Light25>(entity).expect("light").intensity, 90);
    }

    #[test]
    fn a_light_inspects_and_updates_its_ground_colour() {
        let registry = TypeRegistry::with_core_components();
        let mut world = World::new();
        let entity = world
            .spawn((
                Identity(SimId::new(7)),
                Light25 {
                    kind: LightKind::Ambient,
                    radius: 0,
                    intensity: 175,
                    colour: Rgba8::new(116, 134, 166, 255),
                    ground_colour: None,
                },
            ))
            .id();

        let inspected = registry.inspect_entity(&world, entity);
        let light = inspected
            .iter()
            .find(|component| component.info.type_name == "Light25")
            .expect("the light is inspected");
        let fields: Vec<&str> = light.info.fields.iter().map(|field| field.name).collect();
        assert!(
            fields.contains(&"ground_colour"),
            "the fields are {fields:?}"
        );

        registry
            .apply_component_field(
                &mut world,
                entity,
                "Light25",
                "ground_colour",
                &ReflectValue::OptionRgba8(Some([60, 58, 56, 255])),
            )
            .expect("the ground colour is set");
        assert_eq!(
            world.get::<Light25>(entity).expect("light").ground_colour,
            Some(Rgba8::new(60, 58, 56, 255))
        );

        registry
            .apply_component_field(
                &mut world,
                entity,
                "Light25",
                "ground_colour",
                &ReflectValue::OptionRgba8(None),
            )
            .expect("the ground colour is cleared");
        assert_eq!(
            world.get::<Light25>(entity).expect("light").ground_colour,
            None
        );
    }
}
