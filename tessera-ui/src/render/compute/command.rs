//! Compute command trait and related types.

use std::any::Any;

use dyn_clone::DynClone;

use crate::render::SampleRegion;

/// Trait for GPU compute operations that can be dispatched through the unified
/// command system.
pub trait ComputeCommand: DynClone + Any + Send + Sync {
    /// Scene region this command reads.
    fn barrier(&self) -> SampleRegion;
}

impl dyn ComputeCommand {
    /// Returns this command as `&dyn Any`.
    #[inline]
    pub fn as_any(&self) -> &dyn Any {
        self
    }

    /// Returns this command as `&mut dyn Any`.
    #[inline]
    pub fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    /// Returns `true` if the boxed command has concrete type `T`.
    #[inline]
    pub fn is<T: ComputeCommand>(&self) -> bool {
        self.as_any().is::<T>()
    }

    /// Returns a reference to the concrete command if it has type `T`.
    #[inline]
    pub fn downcast_ref<T: ComputeCommand>(&self) -> Option<&T> {
        self.as_any().downcast_ref::<T>()
    }

    /// Returns a mutable reference to the concrete command if it has type `T`.
    #[inline]
    pub fn downcast_mut<T: ComputeCommand>(&mut self) -> Option<&mut T> {
        self.as_any_mut().downcast_mut::<T>()
    }
}

dyn_clone::clone_trait_object!(ComputeCommand);
