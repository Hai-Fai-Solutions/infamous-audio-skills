//! Choosing the audio port layout of a plugin instance before it is activated.

use clack_extensions::audio_ports::{AudioPortInfoBuffer, PluginAudioPorts};
use clack_extensions::audio_ports_config::{AudioPortsConfigBuffer, PluginAudioPortsConfig};
use clack_host::prelude::*;
use infamous_dsp::ChannelSupport;

use super::MAX_CHANNELS;
use super::host::Host;

/// The layout an instance will run with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Layout {
    /// Channels of the main input and output port.
    pub channels: usize,
}

impl Layout {
    /// How the chain must treat an effect with this layout.
    pub fn support(self, wanted: usize) -> ChannelSupport {
        match (wanted, self.channels) {
            (1, 1) | (2, 2) => ChannelSupport::Either,
            (1, _) => ChannelSupport::StereoOnly,
            _ => ChannelSupport::MonoOnly,
        }
    }
}

fn usable(channels: u32) -> Option<usize> {
    let channels = usize::try_from(channels).ok()?;
    (1..=MAX_CHANNELS).contains(&channels).then_some(channels)
}

/// Selects the port configuration that matches `wanted` channels (or the first usable one) and
/// returns the layout. Plugins with sidechain or several output ports are not supported.
pub(super) fn choose(instance: &mut PluginInstance<Host>, wanted: usize) -> Result<Layout, String> {
    let configs: Option<PluginAudioPortsConfig> = instance.plugin_handle().get_extension();
    if let Some(ext) = configs {
        let count = ext.count(&instance.plugin_handle());
        let mut candidates = Vec::new();
        for index in 0..count {
            let mut buffer = AudioPortsConfigBuffer::new();
            let Some(config) = ext.get(&instance.plugin_handle(), index, &mut buffer) else {
                continue;
            };
            if config.input_port_count > 1 || config.output_port_count > 1 {
                continue;
            }
            if let (Some(input), Some(output)) = (config.main_input, config.main_output)
                && input.channel_count == output.channel_count
                && let Some(channels) = usable(input.channel_count)
            {
                candidates.push((config.id, channels));
            }
        }
        let (id, channels) = candidates
            .iter()
            .find(|(_, channels)| *channels == wanted)
            .or(candidates.first())
            .copied()
            .ok_or("the plugin has no mono or stereo layout with a single input and output")?;
        ext.select(&instance.plugin_handle(), id)
            .map_err(|_| "the plugin refused its audio port configuration".to_owned())?;
        return Ok(Layout { channels });
    }

    let ports: Option<PluginAudioPorts> = instance.plugin_handle().get_extension();
    let ports = ports.ok_or("the plugin does not describe its audio ports")?;
    let handle = instance.plugin_handle();
    if ports.count(&handle, true) != 1 || ports.count(&handle, false) != 1 {
        return Err("only plugins with one audio input and one audio output are supported".into());
    }
    let mut buffer = AudioPortInfoBuffer::new();
    let channels = ports
        .get(&handle, 0, true, &mut buffer)
        .and_then(|info| usable(info.channel_count))
        .ok_or("the plugin's audio port is neither mono nor stereo")?;
    Ok(Layout { channels })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn support_follows_the_chain_and_the_layout() {
        assert_eq!(Layout { channels: 1 }.support(1), ChannelSupport::Either);
        assert_eq!(Layout { channels: 2 }.support(2), ChannelSupport::Either);
        assert_eq!(
            Layout { channels: 2 }.support(1),
            ChannelSupport::StereoOnly
        );
        assert_eq!(Layout { channels: 1 }.support(2), ChannelSupport::MonoOnly);
    }

    #[test]
    fn only_mono_and_stereo_are_usable() {
        assert_eq!(usable(1), Some(1));
        assert_eq!(usable(2), Some(2));
        assert_eq!(usable(0), None);
        assert_eq!(usable(6), None);
    }
}
