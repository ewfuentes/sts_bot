#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MapNodeKind {
    Monster,
    Elite,
    Rest,
    Shop,
    Event,
    Treasure,
    Boss,
    Unknown,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct MapNode {
    pub x: u8,
    pub y: u8,
    pub kind: MapNodeKind,
    pub edges: Vec<usize>,
    /// Hidden encounter ID for monster/elite/boss nodes. Not serialized
    /// so the model can't see which enemies it will face.
    #[serde(skip)]
    pub encounter: Option<String>,
    /// Pre-computed seed for this node's RNG (fights, events, etc.).
    #[serde(skip)]
    pub seed: u64,
}

use std::sync::Arc;

/// Encounters left over once the map's own nodes have theirs: the next ones of the act's
/// shuffled lists (`AbstractDungeon.monsterList` / `eliteMonsterList`), for events that
/// start a fight.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SpareEncounters {
    pub hallway: Option<String>,
    pub elite: Option<String>,
}

/// Immutable act map shared across MCTS clones via `Arc`.
#[derive(Debug, Clone)]
pub struct ActMap {
    pub nodes: Arc<Vec<MapNode>>,
    /// Hidden like `MapNode::encounter`, so not serialized.
    pub spares: Arc<SpareEncounters>,
    /// Index of the elite node with the Emerald Key (`MapRoomNode.hasEmeraldKey`), if the map
    /// has one. The player can see it.
    pub emerald_node: Option<usize>,
}

impl ActMap {
    pub fn new(nodes: Vec<MapNode>) -> Self {
        Self::with_spares(nodes, SpareEncounters::default())
    }

    pub fn with_spares(nodes: Vec<MapNode>, spares: SpareEncounters) -> Self {
        Self { nodes: Arc::new(nodes), spares: Arc::new(spares), emerald_node: None }
    }

    /// Number of rows in this act's map grid (7 columns per row).
    pub fn rows(&self) -> usize {
        self.nodes.len() / crate::dungeon::COLS
    }
}

impl serde::Serialize for ActMap {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut s = serializer.serialize_struct("ActMap", 1 + self.emerald_node.is_some() as usize)?;
        s.serialize_field("nodes", self.nodes.as_slice())?;
        if let Some(node) = self.emerald_node {
            s.serialize_field("emerald_node", &node)?;
        }
        s.end()
    }
}

impl<'de> serde::Deserialize<'de> for ActMap {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(serde::Deserialize)]
        struct Helper {
            nodes: Vec<MapNode>,
            #[serde(default)]
            emerald_node: Option<usize>,
        }
        let helper = Helper::deserialize(deserializer)?;
        Ok(ActMap { emerald_node: helper.emerald_node, ..ActMap::new(helper.nodes) })
    }
}
