use std::rc::Rc;

use tessera_ui::{RenderSlot, State, provide_context, remember, tessera};

use crate::router::{RouterController, RouterDestination, back::route_display};

/// Mounts a router at the app root and renders its active destination.
///
/// On Android, system back pops one route and a predictive gesture previews
/// the previous route; on non-Android platforms, a 24dp start-edge swipe drives
/// the same interactive back preview and pop transition.
///
/// Set `.root(...)` to the initial destination unless supplying a controller.
/// Pages can access the controller with [`crate::use_router`]. An optional
/// `.backdrop(...)` slot renders behind the scaled route cards during
/// predictive-back transitions.
#[tessera]
pub fn shard_home(
    #[prop(skip_setter)] root: Option<Rc<dyn RouterDestination>>,
    controller: Option<State<RouterController>>,
    backdrop: Option<RenderSlot>,
) {
    let internal_controller = remember({
        let root = root.clone();
        move || {
            let mut router = RouterController::new();
            if let Some(root) = root {
                router.push_route(root);
            }
            router
        }
    });
    let controller = controller.unwrap_or(internal_controller);

    if root.is_none()
        && controller == internal_controller
        && controller.with(RouterController::is_empty)
    {
        panic!("shard_home requires `root` when `controller` is not provided");
    }

    provide_context(controller, || {
        route_display(controller).backdrop_optional(backdrop);
    });
}

impl ShardHomeBuilder {
    /// Sets the initial destination used when `controller` is omitted.
    pub fn root(&self, root: impl RouterDestination) -> Self {
        self.set_root(Some(Rc::new(root)))
    }
}
