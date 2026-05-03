import { View, Text, StyleSheet } from "react-native";

export default function HomeScreen() {
  return (
    <View style={styles.container}>
      <Text style={styles.text}>Home</Text>
    </View>
  );
}

const styles = StyleSheet.create({
  container: {
    flex: 1,
    backgroundColor: "#101214",
    alignItems: "center",
    justifyContent: "center",
  },
  text: {
    color: "#7E8895",
    fontSize: 16,
  },
});
