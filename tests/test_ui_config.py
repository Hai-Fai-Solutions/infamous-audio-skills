"""Tests for ServerConfig, UiContainer, and container helpers."""

from __future__ import annotations

import os
from pathlib import Path
from unittest.mock import patch

from infamous_audio.adapters.storage.local import LocalProjectStorage
from infamous_audio.ui.config import ServerConfig
from infamous_audio.ui.container import UiContainer, local_container
from infamous_audio.ui.settings import AppSettings, LocalUserSettings, SettingsStore


class TestServerConfigFromEnv:
    def test_from_env_parses_hosts(self) -> None:
        """Parse comma-separated, stripped, lowercased hosts; drop blanks."""
        with patch.dict(os.environ, {"INFAMOUS_AUDIO_ALLOWED_HOSTS": " Studio.LAN , ,b "}):
            config = ServerConfig.from_env()
        assert config.allowed_hosts == frozenset({"studio.lan", "b"})

    def test_from_env_empty(self) -> None:
        """Empty or missing env var yields empty hosts."""
        with patch.dict(os.environ, {"INFAMOUS_AUDIO_ALLOWED_HOSTS": ""}, clear=False):
            config = ServerConfig.from_env()
        assert config.allowed_hosts == frozenset()


class TestServerConfigPaths:
    def test_paths_derive_from_data_dir(self, tmp_path: Path) -> None:
        """settings_path and default_projects_root are relative to data_dir."""
        config = ServerConfig(data_dir=tmp_path / "data")
        assert config.settings_path == tmp_path / "data" / "settings.json"
        assert config.default_projects_root == tmp_path / "data" / "projects"

    def test_settings_path_property(self, tmp_path: Path) -> None:
        """settings_path is data_dir / 'settings.json'."""
        config = ServerConfig(data_dir=tmp_path)
        assert config.settings_path == tmp_path / "settings.json"

    def test_default_projects_root_property(self, tmp_path: Path) -> None:
        """default_projects_root is data_dir / 'projects'."""
        config = ServerConfig(data_dir=tmp_path)
        assert config.default_projects_root == tmp_path / "projects"


class TestLocalContainer:
    def test_fresh_data_dir_uses_default_projects_root(self, tmp_path: Path) -> None:
        """When settings.json doesn't exist, use config.default_projects_root."""
        data_dir = tmp_path / "data"
        config = ServerConfig(data_dir=data_dir)
        container = local_container(config)
        assert container.config is config
        assert container.storage is not None
        # Check that storage root is the default
        assert isinstance(container.storage, LocalProjectStorage)
        assert container.storage.root == config.default_projects_root

    def test_existing_settings_projects_root_wins(self, tmp_path: Path) -> None:
        """When settings.json exists with projects_root, use that instead of default."""
        data_dir = tmp_path / "data"
        custom_root = tmp_path / "custom-projects"
        data_dir.mkdir()
        settings_file = data_dir / "settings.json"

        # Create a settings file with a custom projects_root
        store = SettingsStore(settings_file)
        store.save(AppSettings(projects_root=custom_root))

        config = ServerConfig(data_dir=data_dir)
        container = local_container(config)

        # Should use the projects_root from settings
        assert isinstance(container.storage, LocalProjectStorage)
        assert container.storage.root == custom_root

    def test_local_container_exposes_same_storage_object(self, tmp_path: Path) -> None:
        """local_storage is the same object as storage."""
        config = ServerConfig(data_dir=tmp_path / "data")
        container = local_container(config)
        assert container.local_storage is container.storage


class TestContainerConstruction:
    def test_building_container_creates_no_folders(self, tmp_path: Path) -> None:
        """Building a container must not create any folders."""
        data_dir = tmp_path / "data"
        config = ServerConfig(data_dir=data_dir)

        # Nothing should exist yet
        assert not data_dir.exists()

        # Build container
        local_container(config)

        # Still nothing created
        assert not data_dir.exists()
        # Only data_dir should not exist; we're not checking the storage root here
        # since it's determined by settings.json or the default, which may be elsewhere


class TestUiContainer:
    def test_ui_container_has_required_attributes(self, tmp_path: Path) -> None:
        """UiContainer holds config, storage, user_settings, and optional local_storage."""
        config = ServerConfig(data_dir=tmp_path / "data")
        storage = LocalProjectStorage(tmp_path / "projects")
        settings_store = SettingsStore(tmp_path / "settings.json")
        user_settings = LocalUserSettings(settings_store)

        container = UiContainer(
            config=config,
            storage=storage,
            user_settings=user_settings,
            local_storage=storage,
        )

        assert container.config is config
        assert container.storage is storage
        assert container.user_settings is user_settings
        assert container.local_storage is storage

    def test_ui_container_local_storage_optional(self, tmp_path: Path) -> None:
        """local_storage defaults to None."""
        config = ServerConfig(data_dir=tmp_path / "data")
        storage = LocalProjectStorage(tmp_path / "projects")
        settings_store = SettingsStore(tmp_path / "settings.json")
        user_settings = LocalUserSettings(settings_store)

        container = UiContainer(
            config=config,
            storage=storage,
            user_settings=user_settings,
        )

        assert container.local_storage is None
