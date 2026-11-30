package net.ferrocraft.host;

import java.io.DataInputStream;
import java.io.IOException;

/**
 * The health inputs of the HUD armor row, set from the mirror message before Forge draws: the game mode that
 * PlayerControllerMP.shouldDrawHUD reads, the max health and absorption of the stand-in player, and the living
 * vehicle whose health row GuiIngameForge stacks above the food row.
 */
final class Vitals {
    private final Object mc;
    private final Object player;
    private final Object maxHealth = R.get(R.cls("net.minecraft.entity.SharedMonsterAttributes"), "field_111267_a");
    private Object mount;

    Vitals(Object mc, Object player) {
        this.mc = mc;
        this.player = player;
    }

    /** Reads game mode, max health, absorption and the mount; call before setHealth so the clamp sees the new max. */
    void apply(DataInputStream in) throws IOException {
        int mode = in.readUnsignedByte() & 3;
        float max = in.readFloat();
        float absorption = in.readFloat();
        boolean riding = in.readUnsignedByte() != 0;
        float mountHealth = in.readFloat();
        float mountMax = in.readFloat();

        Object type = R.call(R.cls("net.minecraft.world.WorldSettings$GameType"), "func_77146_a", mode); // getByID
        R.set(R.get(mc, "field_71442_b"), "field_78779_k", type); // playerController.currentGameType
        setMax(player, max);
        R.call(player, "func_110149_m", absorption); // setAbsorptionAmount
        if (riding && mount == null) mount = newMount();
        if (riding) {
            setMax(mount, mountMax);
            R.call(mount, "func_70606_j", mountHealth); // setHealth
        }
        R.set(player, "field_70154_o", riding ? mount : null); // ridingEntity
    }

    Object gameType() {
        return R.get(R.get(mc, "field_71442_b"), "field_78779_k");
    }

    private void setMax(Object entity, float max) {
        R.call(R.call(entity, "func_110148_a", maxHealth), "func_111128_a", (double) max); // getEntityAttribute, setBaseValue
    }

    /** A pig with the watcher slots and attributes that getHealth and getMaxHealth read. */
    private Object newMount() {
        Object e = R.alloc("net.minecraft.entity.passive.EntityPig");
        Object watcher = R.neu("net.minecraft.entity.DataWatcher", e);
        R.set(e, "field_70180_af", watcher); // dataWatcher
        R.set(e, "field_70713_bf", new java.util.HashMap<Object, Object>()); // activePotionsMap
        R.call(watcher, "func_75682_a", 6, 1.0f); // health
        R.call(e, "func_110147_ax"); // applyEntityAttributes
        return e;
    }
}
