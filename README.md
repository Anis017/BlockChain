# Mini blockchain en Rust

Projet composé de deux programmes :

- **server** : stocke les blocs et vérifie leur preuve de travail (proof of work).
- **miner** : récupère les blocs du serveur, mine de nouveaux blocs et les envoie au serveur.

## Structure

```
Cargo.toml            workspace (miner + server)
miner/
  src/block.rs        bloc, hash, preuve de travail
  src/simpletree.rs   arbre générique (fourni)
  src/network.rs      communication avec le serveur (fourni)
  src/miner.rs        blockchain, minage, ligne de commande
  src/lib.rs          exporte block et simpletree pour le serveur
server/
  src/main.rs         serveur HTTP (fourni)
```

## Comment ça marche

### Un bloc (`block.rs`)
Un bloc contient : le hash de son parent, le nom du mineur, un nonce et un `DanceMove`.

- `hash_block` calcule le SHA-256 du bloc.
- `pow_check` vérifie que le hash commence par au moins `difficulty` bits à 0.
- `solve_block` essaie des nonces aléatoires jusqu'à trouver un hash valide.
- `is_genesis` : un bloc genesis n'a pas de parent et a une preuve de travail valide.

### La blockchain (`miner.rs`)
La blockchain est un arbre : chaque bloc est rattaché au bloc dont il porte le hash.

- `new_from_genesis_and_vec` place les blocs dans l'arbre. Elle recommence tant qu'un bloc
  peut encore être placé (les blocs peuvent arriver dans le désordre). Les blocs dont le
  nonce existe déjà sont ignorés. Les blocs sans parent connu sont renvoyés.
- `build_chain` garde les blocs valides, choisit le genesis (le plus petit s'il y en a
  plusieurs) et construit l'arbre.
- `mine` boucle : lire les blocs du serveur, trouver le dernier bloc de la branche la plus
  longue, créer un bloc dessus, essayer de le résoudre, l'envoyer au serveur s'il est résolu.
  S'il n'y a pas encore de genesis, le mineur en mine un.

## Utilisation

Il faut Rust (https://rustup.rs). Depuis la racine du projet :

```
# lancer les tests
cargo test -p miner

# terminal 1 : le serveur (port 8080 par défaut)
cargo run --release -p server -- -d 20

# terminal 2 : un mineur
cargo run --release -p miner -- mine -d 20 -m monnom

# afficher l'arbre des blocs
cargo run --release -p miner -- print -d 20
```

Options :

| Option | Programme | Rôle |
|--------|-----------|------|
| `-d`   | server, miner | difficulté (nombre de bits à 0). **Doit être identique partout.** Défaut : 25 |
| `-p`   | server | port (défaut 8080) |
| `-a`   | server | adresse d'écoute (défaut 0.0.0.0) |
| `-m`   | miner mine | nom du mineur (pensez à changer le nom par défaut) |
| `--max-iter` | miner mine | nombre de hashs essayés avant de relire le serveur (défaut 200000) |

Astuce : avec `-d 20` le minage prend quelques secondes ; avec `-d 25` (défaut) c'est
environ 32 fois plus long.

## Notes

- Le serveur garde les blocs en mémoire : si on l'arrête, tout est perdu.
- Le serveur refuse un bloc dont le nonce existe déjà ou dont la preuve de travail est invalide.
- Dans les tests de `miner.rs`, j'ai retiré les lignes qui utilisaient un `blockids` local
  jamais rempli (elles ne pouvaient pas passer).
