class AudioWorkflowError(Exception):
    """A request cannot be carried out for a reason the user can act on."""


class InvalidProjectName(AudioWorkflowError, ValueError):
    """Project name failed validation."""


class ProjectNotFound(AudioWorkflowError):
    """Project does not exist."""


class UnknownOrg(AudioWorkflowError):
    """Organization does not exist."""
