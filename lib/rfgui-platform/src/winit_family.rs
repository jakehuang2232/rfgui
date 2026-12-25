//! Which window belongs to which. winit knows this on Windows only, and has no
//! dialogs.

struct Member<Id> {
    id: Id,
    owner: Option<Id>,
    dialog: bool,
}

/// All open windows, each after its owner.
pub(crate) struct Family<Id>(Vec<Member<Id>>);

impl<Id> Default for Family<Id> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<Id: Copy + Eq> Family<Id> {
    pub(crate) fn add(&mut self, id: Id, owner: Option<Id>, dialog: bool) {
        self.0.push(Member { id, owner, dialog });
    }

    pub(crate) fn remove(&mut self, id: Id) {
        self.0.retain(|member| member.id != id);
    }

    pub(crate) fn first(&self) -> Option<Id> {
        self.0.first().map(|member| member.id)
    }

    pub(crate) fn roots(&self) -> Vec<Id> {
        let roots = self.0.iter().filter(|member| member.owner.is_none());
        roots.map(|member| member.id).collect()
    }

    fn owner(&self, id: Id) -> Option<Id> {
        self.0.iter().find(|member| member.id == id)?.owner
    }

    /// The window at the top that `id` belongs to, or itself.
    pub(crate) fn root(&self, mut id: Id) -> Id {
        while let Some(owner) = self.owner(id) {
            id = owner;
        }
        id
    }

    /// The owner that `id` keeps from input.
    pub(crate) fn blocked_by(&self, id: Id) -> Option<Id> {
        let member = self.0.iter().find(|member| member.id == id)?;
        member.owner.filter(|_| member.dialog)
    }

    /// The dialog that takes the input of `id`, or the dialog over that.
    pub(crate) fn dialog_over(&self, id: Id) -> Option<Id> {
        let dialog = (self.0.iter()).find(|member| member.dialog && member.owner == Some(id))?;
        Some(self.dialog_over(dialog.id).unwrap_or(dialog.id))
    }

    /// `id`, followed by all that close with it.
    pub(crate) fn with_owned(&self, id: Id) -> Vec<Id> {
        let mut found = vec![id];
        for member in &self.0 {
            if member.owner.is_some_and(|owner| found.contains(&owner)) {
                found.push(member.id);
            }
        }
        found
    }
}

#[cfg(test)]
mod tests;
