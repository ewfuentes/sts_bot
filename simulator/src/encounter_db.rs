use crate::monster_db::MovePattern;

/// An encounter definition: what monsters appear and their configuration.
#[derive(Debug, Clone)]
pub struct EncounterMonster {
    pub id: &'static str,
    pub hp: u16,
    pub move_index: u8,
    /// This monster's own die-roll move order (the mod's per-encounter behavior string),
    /// or None to use the monster_db pattern.
    pub pattern: Option<MovePattern>,
    /// Horizontal position (`x` constructor argument in the mod) when this encounter
    /// involves summoning; `None` otherwise.
    pub x: Option<i16>,
}

/// Shared 8-gremlin pool (`BGExordium.pickTwoGremlins`, BGExordium.java:126-151).
/// Used by Act 1 Gremlin Teams (`BGSpawnTwoGremlinsAction`) and Act 2 Gremlin Leader
/// (`BGGremlinLeader` / `BGSpawnTwoGremlinsForGremlinLeaderAction`).
pub const GREMLIN_POOL: &[(&str, u16)] = &[
    ("BGGremlinAngry", 4),
    ("BGGremlinAngry", 4),
    ("BGGremlinSneaky", 2),
    ("BGGremlinSneaky", 2),
    ("BGGremlinFat", 3),
    ("BGGremlinFat", 3),
    ("BGGremlinWizard", 4),
    ("BGGremlinWizard", 4),
];

/// Extra monsters randomly drawn without replacement from a shared pool when entering
/// an encounter from the map (used by Act 1 Gremlin Teams).
#[derive(Debug, Clone, Copy)]
pub struct EncounterPoolSpawn {
    pub pool: &'static [(&'static str, u16)],
    pub xs: &'static [i16],
}

#[derive(Debug, Clone)]
pub struct EncounterInfo {
    pub id: &'static str,
    pub monsters: &'static [EncounterMonster],
    pub pool_spawn: Option<EncounterPoolSpawn>,
}

/// Which pool an encounter belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum EncounterPool {
    Weak,
    Strong,
    Elite,
    Boss,
}

// ── Act 1 (Exordium) encounters ──

static ACT1_WEAK: &[EncounterInfo] = &[
    EncounterInfo {
        id: "BoardGame:Easy Small Slimes",
        monsters: &[
            EncounterMonster { id: "BGSpikeSlime_S", hp: 3, move_index: 0, pattern: None, x: None },
            EncounterMonster { id: "BGAcidSlime_M", hp: 5, move_index: 0, pattern: None, x: None },
        ],
        pool_spawn: None,
    },
    EncounterInfo {
        id: "BoardGame:Jaw Worm (Easy)",
        monsters: &[EncounterMonster { id: "BGJawWorm", hp: 8, move_index: 0, pattern: Some(MovePattern::DieRoll3([2, 1, 0])), x: None }],
        pool_spawn: None,
    },
    EncounterInfo {
        id: "BoardGame:Cultist",
        monsters: &[EncounterMonster { id: "BGCultist", hp: 9, move_index: 0, pattern: None, x: None }],
        pool_spawn: None,
    },
    EncounterInfo {
        id: "BoardGame:2 Louse",
        monsters: &[
            EncounterMonster { id: "BGRedLouse", hp: 3, move_index: 0, pattern: Some(MovePattern::DieRoll3([1, 2, 0])), x: None },
            EncounterMonster { id: "BGGreenLouse", hp: 3, move_index: 0, pattern: None, x: None },
        ],
        pool_spawn: None,
    },
];

static ACT1_STRONG: &[EncounterInfo] = &[
    EncounterInfo {
        id: "BoardGame:Cultist and SpikeSlime",
        monsters: &[
            EncounterMonster { id: "BGCultist", hp: 9, move_index: 0, pattern: None, x: None },
            EncounterMonster { id: "BGSpikeSlime_M", hp: 5, move_index: 0, pattern: None, x: None },
        ],
        pool_spawn: None,
    },
    EncounterInfo {
        id: "BoardGame:Cultist and Louse",
        monsters: &[
            EncounterMonster { id: "BGCultist", hp: 9, move_index: 0, pattern: None, x: None },
            EncounterMonster { id: "BGGreenLouse", hp: 3, move_index: 0, pattern: None, x: None },
        ],
        pool_spawn: None,
    },
    EncounterInfo {
        id: "BoardGame:Fungi Beasts",
        monsters: &[
            EncounterMonster { id: "BGFungiBeast", hp: 5, move_index: 0, pattern: Some(MovePattern::DieRoll3([0, 1, 2])), x: None },
            EncounterMonster { id: "BGFungiBeast", hp: 5, move_index: 0, pattern: Some(MovePattern::DieRoll3([0, 2, 1])), x: None },
        ],
        pool_spawn: None,
    },
    EncounterInfo {
        id: "BoardGame:Slime Trio",
        monsters: &[
            EncounterMonster { id: "BGSpikeSlime_S", hp: 3, move_index: 0, pattern: None, x: None },
            EncounterMonster { id: "BGAcidSlime_M", hp: 5, move_index: 0, pattern: None, x: None },
            EncounterMonster { id: "BGSpikeSlime_M", hp: 5, move_index: 0, pattern: None, x: None },
        ],
        pool_spawn: None,
    },
    EncounterInfo {
        id: "BoardGame:3 Louse (Hard)",
        monsters: &[
            EncounterMonster { id: "BGRedLouse", hp: 4, move_index: 0, pattern: Some(MovePattern::DieRoll3([1, 2, 2])), x: None },
            EncounterMonster { id: "BGGreenLouse", hp: 3, move_index: 0, pattern: None, x: None },
            EncounterMonster { id: "BGRedLouse", hp: 3, move_index: 0, pattern: Some(MovePattern::DieRoll3([2, 0, 1])), x: None },
        ],
        pool_spawn: None,
    },
    EncounterInfo {
        id: "BoardGame:Large Slime",
        // BoardGame.java:554: new BGAcidSlime_L(-480.0F, 0.0F, false)
        monsters: &[EncounterMonster { id: "BGAcidSlime_L", hp: 8, move_index: 0, pattern: None, x: Some(-480) }],
        pool_spawn: None,
    },
    EncounterInfo {
        id: "BoardGame:Sneaky Gremlin Team",
        // BoardGame.java:555: new BGGremlinSneaky(-220.0F, 0.0F, true)
        // BGSpawnTwoGremlinsAction.POSX = { -160, -10, 200 }; spawns at POSX[1], POSX[2].
        monsters: &[EncounterMonster { id: "BGGremlinSneaky", hp: 2, move_index: 0, pattern: None, x: Some(-220) }],
        pool_spawn: Some(EncounterPoolSpawn { pool: GREMLIN_POOL, xs: &[-10, 200] }),
    },
    EncounterInfo {
        id: "BoardGame:Angry Gremlin Team",
        // BoardGame.java:556: new BGGremlinAngry(-220.0F, 0.0F, true)
        // BGSpawnTwoGremlinsAction.POSX = { -160, -10, 200 }; spawns at POSX[1], POSX[2].
        monsters: &[EncounterMonster { id: "BGGremlinAngry", hp: 4, move_index: 0, pattern: None, x: Some(-220) }],
        pool_spawn: Some(EncounterPoolSpawn { pool: GREMLIN_POOL, xs: &[-10, 200] }),
    },
    EncounterInfo {
        id: "BoardGame:Blue Slaver",
        monsters: &[EncounterMonster { id: "BGBlueSlaver", hp: 10, move_index: 0, pattern: Some(MovePattern::DieRoll3([0, 1, 2])), x: None }],
        pool_spawn: None,
    },
    EncounterInfo {
        id: "BoardGame:Red Slaver",
        monsters: &[EncounterMonster { id: "BGRedSlaver", hp: 10, move_index: 0, pattern: Some(MovePattern::DieRoll3([0, 1, 2])), x: None }],
        pool_spawn: None,
    },
    EncounterInfo {
        id: "BoardGame:Looter",
        // BGLooter.java:59-61: non-hardmode Looter has 9 HP below A7 (7 HP at A7+).
        monsters: &[EncounterMonster { id: "BGLooter", hp: 9, move_index: 0, pattern: None, x: None }],
        pool_spawn: None,
    },
    EncounterInfo {
        id: "BoardGame:Jaw Worm (Medium)",
        monsters: &[EncounterMonster { id: "BGJawWorm", hp: 10, move_index: 0, pattern: Some(MovePattern::DieRoll3([4, 3, 2])), x: None }],
        pool_spawn: None,
    },
];

static ACT1_ELITE: &[EncounterInfo] = &[
    EncounterInfo {
        id: "BoardGame:Gremlin Nob",
        monsters: &[EncounterMonster { id: "BGGremlinNob", hp: 14, move_index: 0, pattern: None, x: None }],
        pool_spawn: None,
    },
    EncounterInfo {
        id: "BoardGame:Lagavulin",
        monsters: &[EncounterMonster { id: "BGLagavulin", hp: 22, move_index: 0, pattern: None, x: None }],
        pool_spawn: None,
    },
    EncounterInfo {
        id: "BoardGame:3 Sentries",
        monsters: &[
            EncounterMonster { id: "BGSentry", hp: 8, move_index: 0, pattern: Some(MovePattern::DieRoll2([2, 0])), x: None },
            EncounterMonster { id: "BGSentry", hp: 7, move_index: 0, pattern: Some(MovePattern::DieRoll2([0, 2])), x: None },
            EncounterMonster { id: "BGSentry", hp: 7, move_index: 0, pattern: Some(MovePattern::DieRoll2([1, 0])), x: None },
        ],
        pool_spawn: None,
    },
];

static ACT1_BOSS: &[EncounterInfo] = &[
    EncounterInfo {
        id: "BoardGame:TheGuardian",
        monsters: &[EncounterMonster { id: "BGTheGuardian", hp: 40, move_index: 0, pattern: None, x: None }],
        pool_spawn: None,
    },
    EncounterInfo {
        id: "BoardGame:Hexaghost",
        monsters: &[EncounterMonster { id: "BGHexaghost", hp: 36, move_index: 0, pattern: None, x: None }],
        pool_spawn: None,
    },
    EncounterInfo {
        id: "BoardGame:SlimeBoss",
        // BGSlimeBoss.java:56: super(..., 0.0F, 28.0F)
        monsters: &[EncounterMonster { id: "BGSlimeBoss", hp: 22, move_index: 0, pattern: None, x: Some(0) }],
        pool_spawn: None,
    },
];

// ── Act 2 (The City) encounters (`BGTheCity.generateStrongEnemies/generateElites/initializeBoss`, `BoardGame.java:581-652`) ──

static ACT2_STRONG: &[EncounterInfo] = &[
    EncounterInfo {
        id: "BoardGame:Centurion A",
        monsters: &[
            // Behavior "B3": die 1-3 Protect (1), die 4-6 Slash (0).
            EncounterMonster { id: "BGCenturion", hp: 15, move_index: 0, pattern: Some(MovePattern::DieRoll2([1, 0])), x: None },
            EncounterMonster { id: "BGHealer", hp: 12, move_index: 0, pattern: None, x: None },
        ],
        pool_spawn: None,
    },
    EncounterInfo {
        id: "BoardGame:Centurion B",
        monsters: &[
            // Behavior "3B": die 1-3 Slash (0), die 4-6 Protect (1).
            EncounterMonster { id: "BGCenturion", hp: 15, move_index: 0, pattern: Some(MovePattern::DieRoll2([0, 1])), x: None },
            EncounterMonster { id: "BGHealer", hp: 12, move_index: 0, pattern: None, x: None },
        ],
        pool_spawn: None,
    },
    EncounterInfo {
        id: "BoardGame:Looter (Hard)",
        monsters: &[
            // BGLooter(..., true): hardmode has 10 HP (`BGLooter.java:65-67`).
            EncounterMonster { id: "BGLooter", hp: 10, move_index: 0, pattern: None, x: None },
            EncounterMonster { id: "BGMugger", hp: 10, move_index: 0, pattern: None, x: None },
        ],
        pool_spawn: None,
    },
    EncounterInfo {
        id: "BoardGame:Another Looter (Hard)",
        monsters: &[
            EncounterMonster { id: "BGLooter", hp: 10, move_index: 0, pattern: None, x: None },
            EncounterMonster { id: "BGMugger", hp: 10, move_index: 0, pattern: None, x: None },
        ],
        pool_spawn: None,
    },
    EncounterInfo {
        id: "BoardGame:Chosen and Cultist",
        monsters: &[
            EncounterMonster { id: "BGChosen", hp: 14, move_index: 0, pattern: None, x: None },
            EncounterMonster { id: "BGCultist", hp: 9, move_index: 0, pattern: None, x: None },
        ],
        pool_spawn: None,
    },
    EncounterInfo {
        id: "BoardGame:Chosen and Byrd",
        monsters: &[
            EncounterMonster { id: "BGChosen", hp: 16, move_index: 0, pattern: None, x: None },
            EncounterMonster { id: "BGByrd", hp: 4, move_index: 0, pattern: None, x: None },
        ],
        pool_spawn: None,
    },
    EncounterInfo {
        id: "BoardGame:Shelled Parasite",
        monsters: &[
            // BGShelledParasite.java:70-73: 18 HP below A7 (16 HP at A7+).
            EncounterMonster { id: "BGShelled Parasite", hp: 18, move_index: 0, pattern: None, x: None },
        ],
        pool_spawn: None,
    },
    EncounterInfo {
        id: "BoardGame:3 Cultists",
        monsters: &[
            EncounterMonster { id: "BGCultist", hp: 9, move_index: 0, pattern: None, x: None },
            EncounterMonster { id: "BGCultist", hp: 9, move_index: 0, pattern: None, x: None },
            EncounterMonster { id: "BGCultist", hp: 9, move_index: 0, pattern: None, x: None },
        ],
        pool_spawn: None,
    },
    EncounterInfo {
        id: "BoardGame:3 Byrds",
        monsters: &[
            // Behavior "1S3" with 5 HP: die 1-2 Peck (0), 3-4 Caw (2), 5-6 Swoop (1).
            EncounterMonster { id: "BGByrd", hp: 5, move_index: 0, pattern: Some(MovePattern::DieRoll3([0, 2, 1])), x: None },
            EncounterMonster { id: "BGByrd", hp: 4, move_index: 0, pattern: None, x: None },
            EncounterMonster { id: "BGByrd", hp: 4, move_index: 0, pattern: None, x: None },
        ],
        pool_spawn: None,
    },
    EncounterInfo {
        id: "BoardGame:SphericGuardian",
        monsters: &[
            EncounterMonster { id: "BGSphericGuardian", hp: 5, move_index: 0, pattern: None, x: None },
        ],
        pool_spawn: None,
    },
    EncounterInfo {
        id: "BoardGame:SnakePlant",
        monsters: &[
            EncounterMonster { id: "BGSnakePlant", hp: 17, move_index: 0, pattern: None, x: None },
        ],
        pool_spawn: None,
    },
    EncounterInfo {
        id: "BoardGame:Snecko",
        monsters: &[
            EncounterMonster { id: "BGSnecko", hp: 23, move_index: 0, pattern: None, x: None },
        ],
        pool_spawn: None,
    },
];

static ACT2_ELITE: &[EncounterInfo] = &[
    EncounterInfo {
        id: "BoardGame:Book of Stabbing",
        // BoardGame.java:636, BGBookOfStabbing.java:57-63 (A0: 30 HP).
        monsters: &[EncounterMonster { id: "BGBookOfStabbing", hp: 30, move_index: 0, pattern: None, x: None }],
        pool_spawn: None,
    },
    EncounterInfo {
        id: "BoardGame:Gremlin Leader",
        // BoardGame.java:637-641, BGGremlinLeader.java:67, 80-85, 102-105.
        // The two dead BGGremlinPlaceholder entries are omitted because initial RallyPoolSlots
        // always summons both initial gremlins at -366 and -170 before Leader at 35.
        monsters: &[EncounterMonster { id: "BGGremlinLeader", hp: 30, move_index: 0, pattern: None, x: Some(35) }],
        pool_spawn: None,
    },
    EncounterInfo {
        id: "BoardGame:Taskmaster",
        // BoardGame.java:642-646: BGBlueSlaver("W2d"), BGTaskmaster (13 HP A0), BGRedSlaver("DV3").
        monsters: &[
            EncounterMonster { id: "BGBlueSlaver", hp: 10, move_index: 0, pattern: Some(MovePattern::DieRoll3([0, 3, 4])), x: None },
            EncounterMonster { id: "BGSlaverBoss", hp: 13, move_index: 0, pattern: None, x: None },
            EncounterMonster { id: "BGRedSlaver", hp: 10, move_index: 0, pattern: Some(MovePattern::DieRoll3([0, 1, 2])), x: None },
        ],
        pool_spawn: None,
    },
];

static ACT2_BOSS: &[EncounterInfo] = &[
    EncounterInfo {
        id: "Automaton",
        // BGTheCity.java:266, BoardGame.java:648, BGBronzeAutomaton.java:52, 64, 89 (spawns BGBronzeOrb at -300).
        monsters: &[EncounterMonster { id: "BGBronzeAutomaton", hp: 55, move_index: 0, pattern: None, x: Some(-50) }],
        pool_spawn: None,
    },
    EncounterInfo {
        id: "Champ",
        // BGTheCity.java:268, BoardGame.java:652, BGChamp.java:77 (A0: 40 HP).
        monsters: &[EncounterMonster { id: "BGChamp", hp: 40, move_index: 0, pattern: None, x: None }],
        pool_spawn: None,
    },
    EncounterInfo {
        id: "Collector",
        // BGTheCity.java:267, BoardGame.java:649-651, BGTheCollector.java:71, 78 (A0: 57 HP, x=60).
        monsters: &[EncounterMonster { id: "BGTheCollector", hp: 57, move_index: 0, pattern: None, x: Some(60) }],
        pool_spawn: None,
    },
];

// ── Act 3 (The Beyond) encounters (`BGTheBeyond.generateStrongEnemies`, `BoardGame.java:654-703`) ──

static ACT3_STRONG: &[EncounterInfo] = &[
    EncounterInfo {
        id: "BoardGame:Jaw Worms (Hard)",
        // Difficulty 2 (BGJawWorm.java): S = Bellow (5), D = Thrash (4), A = Chomp (3).
        monsters: &[
            EncounterMonster { id: "BGJawWorm", hp: 10, move_index: 0, pattern: Some(MovePattern::DieRoll3([5, 4, 3])), x: None },
            EncounterMonster { id: "BGJawWorm", hp: 10, move_index: 0, pattern: Some(MovePattern::DieRoll3([4, 3, 5])), x: None },
            EncounterMonster { id: "BGJawWorm", hp: 10, move_index: 0, pattern: Some(MovePattern::DieRoll3([3, 5, 4])), x: None },
        ],
        pool_spawn: None,
    },
    EncounterInfo {
        id: "BoardGame:Spire Growth",
        monsters: &[EncounterMonster { id: "BGSerpent", hp: 28, move_index: 0, pattern: None, x: None }],
        pool_spawn: None,
    },
    EncounterInfo {
        id: "BoardGame:Exploder and Friends",
        monsters: &[
            EncounterMonster { id: "BGExploder", hp: 8, move_index: 0, pattern: None, x: None },
            // Behavior "3D": die 1-3 Bash (1), die 4-6 Repulse (0).
            EncounterMonster { id: "BGRepulsor", hp: 7, move_index: 0, pattern: Some(MovePattern::DieRoll2([1, 0])), x: None },
            EncounterMonster { id: "BGSpiker", hp: 10, move_index: 0, pattern: None, x: None },
        ],
        pool_spawn: None,
    },
    EncounterInfo {
        id: "BoardGame:Repulsor and Friends",
        monsters: &[
            // Behavior "D3".
            EncounterMonster { id: "BGRepulsor", hp: 7, move_index: 0, pattern: Some(MovePattern::DieRoll2([0, 1])), x: None },
            EncounterMonster { id: "BGExploder", hp: 8, move_index: 0, pattern: None, x: None },
            EncounterMonster { id: "BGSpiker", hp: 10, move_index: 0, pattern: None, x: None },
        ],
        pool_spawn: None,
    },
    EncounterInfo {
        id: "BoardGame:Orb Walker v2.3",
        monsters: &[EncounterMonster { id: "BGOrb Walker", hp: 22, move_index: 0, pattern: Some(MovePattern::DieRoll2([0, 1])), x: None }],
        pool_spawn: None,
    },
    EncounterInfo {
        id: "BoardGame:Orb Walker v3.2",
        monsters: &[EncounterMonster { id: "BGOrb Walker", hp: 22, move_index: 0, pattern: Some(MovePattern::DieRoll2([1, 0])), x: None }],
        pool_spawn: None,
    },
    EncounterInfo {
        id: "BoardGame:Transient",
        monsters: &[EncounterMonster { id: "BGTransient", hp: 99, move_index: 0, pattern: None, x: None }],
        pool_spawn: None,
    },
    EncounterInfo {
        id: "BoardGame:Maw",
        monsters: &[EncounterMonster { id: "BGMaw", hp: 28, move_index: 0, pattern: None, x: None }],
        pool_spawn: None,
    },
    EncounterInfo {
        id: "BoardGame:Writhing Mass",
        monsters: &[EncounterMonster { id: "BGWrithingMass", hp: 27, move_index: 0, pattern: None, x: None }],
        pool_spawn: None,
    },
    EncounterInfo {
        id: "BoardGame:3 Darklings",
        // Behaviors "2S3", "32S", "S32" (S = Harden 0, 2 = Chomp 1, 3 = Nip 2).
        monsters: &[
            EncounterMonster { id: "BGDarkling", hp: 8, move_index: 0, pattern: Some(MovePattern::DieRoll3([1, 0, 2])), x: None },
            EncounterMonster { id: "BGDarkling", hp: 8, move_index: 0, pattern: Some(MovePattern::DieRoll3([2, 1, 0])), x: None },
            EncounterMonster { id: "BGDarkling", hp: 8, move_index: 0, pattern: Some(MovePattern::DieRoll3([0, 2, 1])), x: None },
        ],
        pool_spawn: None,
    },
];

/// `BGTheBeyond.generateElites`, `BoardGame.java:704-712`.
static ACT3_ELITE: &[EncounterInfo] = &[
    EncounterInfo {
        id: "BoardGame:Giant Head",
        monsters: &[EncounterMonster { id: "BGGiantHead", hp: 80, move_index: 0, pattern: None, x: None }],
        pool_spawn: None,
    },
    EncounterInfo {
        id: "BoardGame:Nemesis",
        monsters: &[EncounterMonster { id: "BGNemesis", hp: 30, move_index: 0, pattern: None, x: None }],
        pool_spawn: None,
    },
    EncounterInfo {
        id: "BoardGame:Reptomancer",
        // Summons BGSnakeDagger at 210 and -220.
        monsters: &[EncounterMonster { id: "BGReptomancer", hp: 35, move_index: 0, pattern: None, x: Some(-20) }],
        pool_spawn: None,
    },
];

/// `BGTheBeyond.initializeBoss`, `BoardGame.java:713-723`. The boss list and the rewards list
/// use the base game's keys, without "BoardGame:".
static ACT3_BOSS: &[EncounterInfo] = &[
    EncounterInfo {
        id: "Awakened One",
        monsters: &[
            EncounterMonster { id: "BGCultist", hp: 9, move_index: 0, pattern: None, x: None },
            EncounterMonster { id: "BGCultist", hp: 9, move_index: 0, pattern: None, x: None },
            EncounterMonster { id: "BGAwakenedOne", hp: 50, move_index: 0, pattern: None, x: None },
        ],
        pool_spawn: None,
    },
    EncounterInfo {
        id: "Time Eater",
        monsters: &[EncounterMonster { id: "BGTimeEater", hp: 60, move_index: 0, pattern: None, x: None }],
        pool_spawn: None,
    },
    EncounterInfo {
        id: "Donu and Deca",
        monsters: &[
            EncounterMonster { id: "BGDeca", hp: 50, move_index: 0, pattern: None, x: None },
            EncounterMonster { id: "BGDonu", hp: 50, move_index: 0, pattern: None, x: None },
        ],
        pool_spawn: None,
    },
];

/// `BGTheEnding.initializeBoss`. The Heart is Act 4's only fight below Ascension 11.
static ACT4_BOSS: &[EncounterInfo] = &[EncounterInfo {
    id: "The Heart",
    monsters: &[EncounterMonster { id: "BGCorruptHeart", hp: 100, move_index: 0, pattern: None, x: None }],
    pool_spawn: None,
}];

/// Exact per-encounter rewards from `BoardGame/monsters/MonsterGroupRewardsList.java`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EncounterRewards {
    pub gold: u16,
    pub potion: bool,
    pub relic: bool,
}

pub fn rewards_for(id: &str) -> Option<EncounterRewards> {
    let r = |gold, potion, relic| Some(EncounterRewards { gold, potion, relic });
    match id {
        // Act 1 hallways
        "BoardGame:Cultist" | "BGCultist" => r(1, false, false),
        "BoardGame:Jaw Worm (Easy)" => r(1, true, false),
        "BoardGame:2 Louse" => r(1, false, false),
        "BoardGame:Easy Small Slimes" => r(0, true, false),
        "BoardGame:Cultist and SpikeSlime" => r(1, true, false),
        "BoardGame:Cultist and Louse" => r(1, false, false),
        "BoardGame:Fungi Beasts" => r(1, true, false),
        "BoardGame:Slime Trio" => r(1, false, false),
        "BoardGame:3 Louse (Hard)" => r(1, false, false),
        "BoardGame:Large Slime" => r(1, true, false),
        "BoardGame:Sneaky Gremlin Team" => r(1, true, false),
        "BoardGame:Angry Gremlin Team" => r(2, false, false),
        "BoardGame:Blue Slaver" => r(2, false, false),
        "BoardGame:Red Slaver" => r(1, false, false),
        "BoardGame:Looter" => r(0, true, false),
        "BoardGame:Jaw Worm (Medium)" => r(1, false, false),
        "BoardGame:A7 Looter and Acid Slime" => r(0, true, false),
        "BoardGame:A7 Jaw Worm and Spike Slime" => r(1, false, false),
        // Act 1 elites & bosses
        "BoardGame:Lagavulin" | "BoardGame:Gremlin Nob" | "BoardGame:3 Sentries" => r(2, false, true),
        "BoardGame:TheGuardian" | "The Guardian"
        | "BoardGame:Hexaghost" | "Hexaghost"
        | "BoardGame:SlimeBoss" | "Slime Boss" => r(3, false, false),
        // Act 2 hallways, elites, bosses
        "BoardGame:Centurion A" | "BoardGame:3 Byrds" | "BoardGame:SphericGuardian"
        | "BoardGame:SnakePlant" | "BoardGame:Snecko"
        | "BoardGame:A7 Spheric Guardian and Sentry A" => r(1, false, false),
        "BoardGame:Centurion B" | "BoardGame:Chosen and Cultist" => r(1, true, false),
        "BoardGame:Looter (Hard)" | "BoardGame:Another Looter (Hard)"
        | "BoardGame:Shelled Parasite"
        | "BoardGame:A7 Shelled Parasite and Fungi Beast" => r(0, true, false),
        "BoardGame:Chosen and Byrd" | "BoardGame:3 Cultists" => r(2, false, false),
        "BoardGame:Book of Stabbing" | "BoardGame:Gremlin Leader" | "BoardGame:Taskmaster" => r(2, false, true),
        "Automaton" | "Champ" | "Collector" => r(3, false, false),
        // Act 3 hallways, elites, bosses
        "BoardGame:Jaw Worms (Hard)" | "BoardGame:Transient" => r(2, false, false),
        "BoardGame:Spire Growth" => r(1, true, false),
        "BoardGame:Exploder and Friends" | "BoardGame:Orb Walker v2.3"
        | "BoardGame:Orb Walker v3.2" | "BoardGame:Maw"
        | "BoardGame:A7 Exploder and Friends" => r(1, false, false),
        "BoardGame:Repulsor and Friends" | "BoardGame:Writhing Mass"
        | "BoardGame:3 Darklings" | "BoardGame:A7 Repulsor and Friends" => r(0, true, false),
        "BoardGame:Giant Head" | "BoardGame:Nemesis" | "BoardGame:Reptomancer" => r(3, false, true),
        "BoardGame:Shield and Spear" => r(0, false, true),
        "Time Eater" | "Awakened One" | "Donu and Deca" | "The Heart" => r(0, false, false),
        _ => None,
    }
}

pub fn is_elite(id: &str) -> bool {
    ACT1_ELITE.iter().chain(ACT2_ELITE.iter()).chain(ACT3_ELITE.iter()).any(|e| e.id == id)
        || matches!(id, "UNKNOWN_ELITE" | "BoardGame:Shield and Spear")
        || id.contains("Elite")
}

pub fn is_boss(id: &str) -> bool {
    ACT1_BOSS
        .iter()
        .chain(ACT2_BOSS.iter())
        .chain(ACT3_BOSS.iter())
        .chain(ACT4_BOSS.iter())
        .any(|e| e.id == id)
        || matches!(id, "UNKNOWN_BOSS" | "The Guardian" | "Hexaghost" | "Slime Boss")
        || id.contains("BOSS")
}

pub fn lookup(id: &str) -> Option<&'static EncounterInfo> {
    ACT1_WEAK.iter()
        .chain(ACT1_STRONG.iter())
        .chain(ACT1_ELITE.iter())
        .chain(ACT1_BOSS.iter())
        .chain(ACT2_STRONG.iter())
        .chain(ACT2_ELITE.iter())
        .chain(ACT2_BOSS.iter())
        .chain(ACT3_STRONG.iter())
        .chain(ACT3_ELITE.iter())
        .chain(ACT3_BOSS.iter())
        .chain(ACT4_BOSS.iter())
        .find(|e| e.id == id)
}

/// Get the list of encounter IDs for a given act and pool.
pub fn encounter_pool(act: u8, pool: EncounterPool) -> Vec<&'static str> {
    let encounters = match (act, pool) {
        (1, EncounterPool::Weak) => ACT1_WEAK,
        (1, EncounterPool::Strong) => ACT1_STRONG,
        (1, EncounterPool::Elite) => ACT1_ELITE,
        (1, EncounterPool::Boss) => ACT1_BOSS,
        (2, EncounterPool::Strong) => ACT2_STRONG,
        (2, EncounterPool::Elite) => ACT2_ELITE,
        (2, EncounterPool::Boss) => ACT2_BOSS,
        (3, EncounterPool::Strong) => ACT3_STRONG,
        (3, EncounterPool::Elite) => ACT3_ELITE,
        (3, EncounterPool::Boss) => ACT3_BOSS,
        (4, EncounterPool::Boss) => ACT4_BOSS,
        _ => return vec![],
    };
    encounters.iter().map(|e| e.id).collect()
}
